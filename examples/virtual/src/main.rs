use std::env;
use std::io;
use std::process::ExitCode;

use harp_fixture::{SCHEDULED_CAPACITY, Scratch};
use harp_linux::{Port, run_with_schedule, stop_on_signal};

const USAGE: &str = "\
Usage: harp-virtual [--link PATH]
       harp-virtual --port PATH

Run the Harp verification fixture until Ctrl+C.

  --link PATH  Create a virtual serial port with a symbolic link at PATH.
               Without options, print the port's /dev/pts path. Linux only.
  --port PATH  Serve an existing serial port.";

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let args: Option<Vec<_>> = args.iter().map(|arg| arg.to_str()).collect();
    let is_path = |path: &str| !path.is_empty() && !path.starts_with('-');
    let port = match args.as_deref() {
        Some(["-h" | "--help"]) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some(["--port", path]) if is_path(path) => Port::open(path)
            .map_err(|error| io::Error::new(error.kind(), format!("{path}: {error}"))),
        #[cfg(target_os = "linux")]
        Some([]) => Port::create(None),
        #[cfg(target_os = "linux")]
        Some(["--link", path]) if is_path(path) => Port::create(Some(path.as_ref())),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match port.and_then(serve) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("harp-virtual: {error}");
            ExitCode::FAILURE
        }
    }
}

fn serve(port: Port) -> io::Result<()> {
    run_with_schedule::<Scratch, SCHEDULED_CAPACITY>(port, stop_on_signal()?, |_, _| {})
}
