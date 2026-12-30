#![cfg(target_os = "linux")]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serialport::{SerialPort, TTYPort};

const READ_NAME: [u8; 6] = [1, 4, 12, 255, 1, 17];
const FIXTURE_NAME_PAYLOAD: &[u8; 25] = b"core.rust.fixture\0\0\0\0\0\0\0\0";
const ENTER_BOOTLOADER: [u8; 7] = [2, 5, 11, 255, 1, 32, 50];

/// Start the program and return the path it reports.
fn start(args: &[&str]) -> (Child, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_harp-virtual"))
        .args(args)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stderr.as_mut().unwrap())
        .read_line(&mut line)
        .unwrap();
    let path = line.trim().strip_prefix("core.rust.fixture listening on ");
    (child, path.expect(&line).into())
}

fn request(port: &mut TTYPort, frame: &[u8], reply: usize) -> Vec<u8> {
    port.set_timeout(Duration::from_secs(2)).unwrap();
    port.write_all(frame).unwrap();
    let mut bytes = vec![0; reply];
    port.read_exact(&mut bytes).unwrap();
    bytes
}

#[test]
fn signals_exit_cleanly_and_remove_the_link() {
    for signal in ["INT", "TERM"] {
        let link =
            std::env::temp_dir().join(format!("harp-virtual-{signal}-{}", std::process::id()));
        let (mut child, path) = start(&["--link", link.to_str().unwrap()]);
        assert_eq!(path, link.to_str().unwrap());
        assert!(link.exists());
        let sent = Command::new("kill")
            .args(["-s", signal, &child.id().to_string()])
            .status()
            .unwrap();
        assert!(sent.success());
        assert!(child.wait().unwrap().success());
        assert!(fs::symlink_metadata(&link).is_err());
    }
}

#[test]
fn a_virtual_port_replies_before_the_bootloader_exit() {
    let (mut child, path) = start(&[]);
    let mut client = TTYPort::open(&serialport::new(path, 115_200)).unwrap();
    let name = request(&mut client, &READ_NAME, 37);
    assert_eq!(&name[11..36], FIXTURE_NAME_PAYLOAD);
    let reply = request(&mut client, &ENTER_BOOTLOADER, 13);
    assert_eq!(reply[..5], [2, 11, 11, 255, 0x11]);
    assert!(child.wait().unwrap().success());
}

#[test]
fn an_existing_port_is_served() {
    let (mut client, device) = TTYPort::pair().unwrap();
    let path = device.name().unwrap();
    let (mut child, reported) = start(&["--port", &path]);
    assert_eq!(reported, path);
    let name = request(&mut client, &READ_NAME, 37);
    assert_eq!(&name[11..36], FIXTURE_NAME_PAYLOAD);
    child.kill().unwrap();
    child.wait().unwrap();
}
