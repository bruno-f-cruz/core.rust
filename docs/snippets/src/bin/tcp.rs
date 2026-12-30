// ANCHOR: serve
use std::io::{self, ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use harp_device::runtime::{Action, Application, Device};
use harp_linux::now_us; // monotonic microseconds

/// Serve one controller until it disconnects or requests a reset.
fn serve<A: Application>(
    device: &mut Device<A>,
    stream: &mut TcpStream,
) -> io::Result<Option<Action>> {
    stream.set_read_timeout(Some(Duration::from_millis(1)))?;
    let mut byte = [0];
    loop {
        match stream.read(&mut byte) {
            Ok(0) => return Ok(None),
            Ok(_) => {
                if let Some(reply) = device.receive(byte[0], now_us()) {
                    stream.write_all(reply)?;
                    // Finish a register dump before anything else.
                    while let Some(frame) = device.next_dump(now_us()) {
                        stream.write_all(frame)?;
                    }
                }
                if let Some(action) = device.take_action() {
                    return Ok(Some(action));
                }
            }
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(error) => return Err(error),
        }
        device.service(now_us(), |_app, _events| {
            // Read inputs and send events here.
        });
        if let Some(frame) = device.periodic(now_us()) {
            stream.write_all(frame)?;
        }
        while let Some(frame) = device.next_event(now_us()) {
            stream.write_all(frame)?;
        }
    }
}
// ANCHOR_END: serve

// ANCHOR: main
fn main() -> io::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:4000")?;
    let mut device = Device::<harp_fixture::Scratch>::new(now_us());
    loop {
        let (mut stream, _) = listener.accept()?;
        let result = serve(&mut device, &mut stream);
        // Return to Standby and drop whatever was waiting to be sent.
        device.disconnect_at(now_us());
        match result {
            Ok(Some(Action::Reboot)) => device = Device::new(now_us()),
            Ok(Some(Action::Bootloader)) => return Ok(()),
            Ok(None) => {}
            Err(error) => eprintln!("connection lost: {error}"),
        }
    }
}
// ANCHOR_END: main

#[cfg(test)]
mod tests {
    use super::*;
    use harp_protocol::{Frame, MessageKind, decode_prefix};

    fn read_frame(stream: &mut TcpStream) -> Vec<u8> {
        let mut bytes = vec![0; 2];
        stream.read_exact(&mut bytes).unwrap();
        bytes.resize(usize::from(bytes[1]) + 2, 0);
        stream.read_exact(&mut bytes[2..]).unwrap();
        bytes
    }

    fn summary(bytes: &[u8]) -> (MessageKind, u8) {
        let (
            Frame {
                message_type,
                address,
                ..
            },
            _,
        ) = decode_prefix(bytes).unwrap();
        assert!(!message_type.error);
        (message_type.kind, address)
    }

    #[test]
    fn replies_dumps_and_sends_heartbeats_over_tcp() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut device = Device::<harp_fixture::Scratch>::new(now_us());
            serve(&mut device, &mut stream).unwrap()
        });

        // Set Active, heartbeat and dump in R_OPERATION_CTRL.
        client.write_all(&[2, 5, 10, 255, 1, 0x0D, 0x1E]).unwrap();
        assert_eq!(summary(&read_frame(&mut client)), (MessageKind::Write, 10));
        let mut dumped = Vec::new();
        while dumped.last() != Some(&33) {
            let (kind, address) = summary(&read_frame(&mut client));
            assert_eq!(kind, MessageKind::Read);
            dumped.push(address);
        }
        assert_eq!(dumped, (0..=19).chain(32..=33).collect::<Vec<_>>());
        assert_eq!(summary(&read_frame(&mut client)), (MessageKind::Event, 18));

        drop(client);
        assert_eq!(server.join().unwrap(), None);
    }
}
