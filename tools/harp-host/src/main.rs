use std::env;
use std::io::{self, ErrorKind};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use harp_fixture::{Action, Device};
use serialport::SerialPort;

const USAGE: &str = "Usage: harp-host --port PATH";
const BAUD_RATE: u32 = 115_200;
const POLL_INTERVAL: Duration = Duration::from_millis(10);

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let flag = args.next();
    let port = args.next();
    match (
        flag.as_deref().and_then(|flag| flag.to_str()),
        port.as_deref().and_then(|port| port.to_str()),
        args.next(),
    ) {
        (Some("-h" | "--help"), None, None) if port.is_none() => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        (Some("--port"), Some(path), None) if !path.is_empty() && !path.starts_with('-') => {
            match open_and_serve(path) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("harp-host ({path}): {error}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn open_and_serve(path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let mut port = serialport::new(path, BAUD_RATE)
        .timeout(POLL_INTERVAL)
        .open()?;
    eprintln!("Harp fixture listening on {path}");
    Ok(serve(port.as_mut())?)
}

fn serve(port: &mut dyn SerialPort) -> io::Result<()> {
    let start = Instant::now();
    let now_us = || start.elapsed().as_micros() as u64;
    let mut device = Device::new(now_us());
    let mut input = [0; 64];

    loop {
        if let Some(frame) = device.periodic(now_us()) {
            port.write_all(frame)?;
        }

        let count = match port.read(&mut input) {
            Ok(0) => return Ok(()),
            Ok(count) => count,
            Err(error) if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::Interrupted) => {
                continue;
            }
            Err(error) => return Err(error),
        };

        for &byte in &input[..count] {
            let response = device.receive(byte, now_us());
            let replied = response.is_some();
            if let Some(frame) = response {
                port.write_all(frame)?;
            }

            // Deliver any acknowledgement before resetting the fixture.
            if let Some(action) = device.take_action() {
                if replied {
                    port.flush()?;
                }
                match action {
                    Action::Reboot => device = Device::new(now_us()),
                    Action::Bootloader => {
                        eprintln!("Bootloader requested. Exiting the host fixture.");
                        return Ok(());
                    }
                }
            } else if replied {
                while let Some(frame) = device.next_dump(now_us()) {
                    port.write_all(frame)?;
                }
            }
        }
    }
}
