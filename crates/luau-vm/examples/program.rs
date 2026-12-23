//! A program with functions for scripts. Runs the files it is given, one after the other in one VM.

use std::{env, error::Error, ffi::CString, fs, process::ExitCode, thread};

use luau_vm::Vm;

type Outcome = Result<ExitCode, Box<dyn Error + Send + Sync>>;

fn main() -> Outcome {
    // A new thread has the stack that `Vm::run` asks for. On Windows the first one does not.
    thread::spawn(run).join().unwrap()
}

fn run() -> Outcome {
    let mut vm = Vm::new()?;
    vm.register(c"add", |state| {
        let sum = state.number(1) + state.number(2);
        state.return_number(sum)
    })?;
    vm.register(c"size", |state| {
        let size = state.text(1).len();
        state.return_number(size as f64)
    })?;
    vm.register(c"fail", |state| state.raise("not today"))?;
    vm.register(c"broken", |_| panic!("a bug"))?;

    let mut status = ExitCode::SUCCESS;
    for file in env::args().skip(1) {
        let name = CString::new(format!("@{file}"))?;
        if let Err(error) = vm.run(&name, &fs::read(file)?) {
            eprintln!("{error}");
            status = ExitCode::FAILURE;
        }
    }
    Ok(status)
}
