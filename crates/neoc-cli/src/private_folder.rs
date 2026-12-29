//! Whether a folder is one that only the user of this process can put files into. The answers that neoc keeps count only in
//! such a folder.
//!
//! This one check is enough, without one for the folders around it or for the files: only the owner can have made files in
//! such a folder, and the name of each answer says which scope it is for. So a folder or a file that somebody else has moved
//! here answers nothing that its owner has not answered.

use std::{io, path::Path};

const PROBLEM: &str = "it is not a folder of yours that only you can write to";

/// Fails if somebody else could have put a file there. The error is of the kind `NotFound` if there is nothing.
#[cfg(unix)]
pub fn check_only_ours(folder: &Path) -> io::Result<()> {
    use std::{fs, os::unix::fs::MetadataExt};

    let found = fs::symlink_metadata(folder)?;
    let us = rustix::process::geteuid().as_raw();
    if !found.is_dir() || found.uid() != us || found.mode() & 0o022 != 0 {
        return Err(io::Error::other(PROBLEM));
    }
    Ok(())
}

/// Fails if somebody else could have put a file there. The error is of the kind `NotFound` if there is nothing.
#[cfg(windows)]
pub fn check_only_ours(folder: &Path) -> io::Result<()> {
    windows::check_only_ours(folder)
}

/// neoc does not know who can write to a folder here.
#[cfg(not(any(unix, windows)))]
pub fn check_only_ours(_: &Path) -> io::Result<()> {
    Err(io::Error::other(PROBLEM))
}

#[cfg(windows)]
mod windows {
    use std::{
        ffi::c_void,
        fs::{File, OpenOptions},
        io,
        os::windows::{
            fs::OpenOptionsExt,
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
        },
        path::Path,
        ptr,
    };

    use windows_sys::Win32::{
        Foundation::{ERROR_SUCCESS, GENERIC_ALL, GENERIC_WRITE, LocalFree},
        Security::{
            ACCESS_ALLOWED_ACE, ACE_HEADER, ACL,
            Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
            DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetTokenInformation, INHERIT_ONLY_ACE,
            IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, TOKEN_QUERY,
            TOKEN_USER, TokenUser, WinBuiltinAdministratorsSid, WinCreatorOwnerRightsSid,
            WinLocalSystemSid,
        },
        Storage::FileSystem::{
            FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_DELETE_CHILD, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, READ_CONTROL, WRITE_DAC,
            WRITE_OWNER,
        },
        System::{
            SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE},
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    };

    use super::PROBLEM;

    /// What lets somebody put another file into a folder, or give themselves the right to.
    const CAN_CHANGE: u32 = FILE_ADD_FILE
        | FILE_ADD_SUBDIRECTORY
        | FILE_DELETE_CHILD
        | WRITE_DAC
        | WRITE_OWNER
        | GENERIC_WRITE
        | GENERIC_ALL;

    pub fn check_only_ours(folder: &Path) -> io::Result<()> {
        let folder = open(folder)?;
        let found = folder.metadata()?;
        // A link or a junction is no folder here, because it was opened itself.
        if !found.is_dir() || found.file_type().is_symlink() {
            return Err(io::Error::other(PROBLEM));
        }
        let user = User::of_process()?;
        Security::of(&folder)?.check(&user)
    }

    /// Without following a link, so that all that is asked about is one and the same.
    fn open(folder: &Path) -> io::Result<File> {
        OpenOptions::new()
            .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(folder)
    }

    /// Holds what the system says about the user of this process. In `u64`, so that it is aligned for what is in it.
    struct User(Vec<u64>);

    impl User {
        fn of_process() -> io::Result<Self> {
            let mut token = ptr::null_mut();
            // SAFETY: the handle of this process needs no closing, and `token` is a place for one handle.
            let opened =
                unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) };
            if opened == 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: the system has just opened it for this, and nothing else closes it.
            let token = unsafe { OwnedHandle::from_raw_handle(token) };
            let mut size = 0;
            // SAFETY: with no room, this only says how much it needs.
            unsafe {
                GetTokenInformation(
                    token.as_raw_handle(),
                    TokenUser,
                    ptr::null_mut(),
                    0,
                    &raw mut size,
                )
            };
            if size == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut user = vec![0_u64; (size as usize).div_ceil(size_of::<u64>())];
            // SAFETY: there is room for `size` bytes.
            let found = unsafe {
                GetTokenInformation(
                    token.as_raw_handle(),
                    TokenUser,
                    user.as_mut_ptr().cast(),
                    size,
                    &raw mut size,
                )
            };
            if found == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(user))
        }

        fn sid(&self) -> PSID {
            // SAFETY: the system has written a `TOKEN_USER` there, which is aligned. What it points to is behind it.
            unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
        }

        /// Whether this one may change the folder: the user, and those who can do so whatever it says.
        ///
        /// # Safety
        /// `sid` must point to a SID.
        unsafe fn trusts(&self, sid: PSID) -> bool {
            // The last one stands for the owner, who is trusted.
            let known = [
                WinLocalSystemSid,
                WinBuiltinAdministratorsSid,
                WinCreatorOwnerRightsSid,
            ];
            // SAFETY: both are SIDs, as the caller and `of_process` say.
            unsafe {
                EqualSid(sid, self.sid()) != 0
                    || known.iter().any(|&kind| IsWellKnownSid(sid, kind) != 0)
            }
        }
    }

    /// Who owns a folder, and who may do what with it. The system allocates the descriptor, and the two others point into it.
    struct Security {
        descriptor: PSECURITY_DESCRIPTOR,
        owner: PSID,
        dacl: *mut ACL,
    }

    impl Security {
        fn of(folder: &File) -> io::Result<Self> {
            let mut security = Self {
                descriptor: ptr::null_mut(),
                owner: ptr::null_mut(),
                dacl: ptr::null_mut(),
            };
            // SAFETY: the handle is open with `READ_CONTROL`, each pointer is a place for what is asked for, and nothing else
            // is asked for.
            let error = unsafe {
                GetSecurityInfo(
                    folder.as_raw_handle(),
                    SE_FILE_OBJECT,
                    OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                    &raw mut security.owner,
                    ptr::null_mut(),
                    &raw mut security.dacl,
                    ptr::null_mut(),
                    &raw mut security.descriptor,
                )
            };
            if error != ERROR_SUCCESS {
                return Err(io::Error::from_raw_os_error(error.cast_signed()));
            }
            Ok(security)
        }

        fn check(&self, user: &User) -> io::Result<()> {
            let problem = || Err(io::Error::other(PROBLEM));
            // Without a list, everybody may do everything.
            if self.owner.is_null() || self.dacl.is_null() {
                return problem();
            }
            // SAFETY: the system has made `owner` point to a SID in the descriptor, which lives as long as `self`.
            if !unsafe { user.trusts(self.owner) } {
                return problem();
            }
            // SAFETY: `dacl` is not null, so it points to a list in the descriptor.
            let count = unsafe { (*self.dacl).AceCount };
            for index in 0..u32::from(count) {
                let mut entry: *mut c_void = ptr::null_mut();
                // SAFETY: as above, and `entry` is a place for one pointer.
                if unsafe { GetAce(self.dacl, index, &raw mut entry) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                // SAFETY: each entry starts with such a header.
                let header = unsafe { &*entry.cast::<ACE_HEADER>() };
                let kind = u32::from(header.AceType);
                // Such an entry is only for what is made in the folder.
                if u32::from(header.AceFlags) & INHERIT_ONLY_ACE != 0
                    || kind == ACCESS_DENIED_ACE_TYPE
                {
                    continue;
                }
                // neoc cannot tell what other kinds of entries allow.
                if kind != ACCESS_ALLOWED_ACE_TYPE {
                    return problem();
                }
                let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
                // SAFETY: an entry of this kind is such a structure, with a SID that starts at `SidStart`.
                let (mask, sid) =
                    unsafe { ((*entry).Mask, (&raw mut (*entry).SidStart).cast::<c_void>()) };
                // SAFETY: as above.
                if mask & CAN_CHANGE != 0 && !unsafe { user.trusts(sid) } {
                    return problem();
                }
            }
            Ok(())
        }
    }

    impl Drop for Security {
        fn drop(&mut self) {
            // SAFETY: it is null, or what `GetSecurityInfo` has allocated, which nothing uses any more.
            unsafe { LocalFree(self.descriptor) };
        }
    }
}
