use std::ffi::CStr;

use luau_sys::find_global_requires;

/// The byte offsets where the source names the global `require`, in their order. Luau's parser finds them, so a local, a parameter or a
/// member with this name is none. Those in types and type functions count too, although they do not run with the script.
///
/// The source need not be UTF-8, as for Luau. Give the thread [`Vm::STACK_SIZE`](crate::Vm::STACK_SIZE) of stack.
///
/// Returns an error if the source is no valid Luau, or is nested too deeply.
pub fn global_requires(source: &[u8]) -> Result<Vec<usize>, String> {
    let mut marks = vec![0; source.len()];
    // SAFETY: both have as many bytes as it says.
    let problem =
        unsafe { find_global_requires(source.as_ptr().cast(), source.len(), marks.as_mut_ptr()) };
    if !problem.is_null() {
        // SAFETY: it is a text that is there for ever.
        let problem = unsafe { CStr::from_ptr(problem) };
        return Err(problem.to_string_lossy().into_owned());
    }
    let marked = marks.iter().enumerate().filter(|(_, mark)| **mark != 0);
    Ok(marked.map(|(at, _)| at).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_globals_and_no_locals() {
        // A `$` is before each that counts.
        let marked = "local a = $require('./a')\r\n\
            local shop = { require = a.require, b = a:require() }\n\
            print(`ä{$require('./b')} require`, 'ä', $require) -- require\n\
            do local require = $require; require('./local') end\n\
            local function load(require) return require('./parameter') end\n\
            type C = typeof($require('./c'))\n\
            function $require() end\n\
            return ($require)('./d')";
        let mut source = String::new();
        let mut expected = Vec::new();
        for part in marked.split_inclusive('$') {
            source.push_str(part.trim_end_matches('$'));
            if part.ends_with('$') {
                expected.push(source.len());
            }
        }
        assert_eq!(global_requires(source.as_bytes()), Ok(expected));
        assert_eq!(global_requires(b""), Ok(Vec::new()));
    }

    #[test]
    fn a_source_need_not_be_utf_8() {
        let source = b"--[[ \xe4 ]] require('./a')\nprint('\xff\xc3', require('./b'))";
        let word = b"require";
        let places = source.windows(word.len()).enumerate();
        let places = places.filter(|(_, part)| part == word).map(|(at, _)| at);
        assert_eq!(global_requires(source), Ok(Vec::from_iter(places)));
    }

    #[test]
    fn a_syntax_error_is_an_error() {
        let error = global_requires(b"require('./a'").unwrap_err();
        assert_eq!(error, "the source has a syntax error");
    }
}
