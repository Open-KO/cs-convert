use std::{
    io::{self, Write},
    process::ExitCode,
};

fn main() -> ExitCode {
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    let registry = match cs_convert::stock_registry() {
        Ok(registry) => registry,
        Err(error) => {
            let _ = writeln!(stderr, "cs-convert: {error}");
            return ExitCode::FAILURE;
        }
    };
    cs_convert::cli::run(&registry, std::env::args_os(), &mut stdout, &mut stderr).into()
}
