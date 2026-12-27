#![no_std]
#![no_main]

use cortex_m::peripheral::SCB;
use embassy_executor::Spawner;
use embassy_futures::join::join;
use embassy_futures::select::{Either, select};
use embassy_rp::bind_interrupts;
use embassy_rp::peripherals::USB;
use embassy_rp::usb::{Driver, InterruptHandler};
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::{Instant, Timer};
use embassy_usb::class::cdc_acm::{CdcAcmClass, ControlChanged, Receiver, Sender, State};
use embassy_usb::driver::EndpointError;
use harp_embassy::{Action, Device};
use panic_halt as _;

const PACKET_SIZE: usize = 64;

type UsbDriver<'d> = Driver<'d, USB>;
type Deconfigured = Signal<NoopRawMutex, ()>;

struct ConfigurationHandler<'a>(&'a Deconfigured);

impl embassy_usb::Handler for ConfigurationHandler<'_> {
    fn configured(&mut self, configured: bool) {
        if !configured {
            self.0.signal(());
        }
    }
}

bind_interrupts!(struct Irqs {
    USBCTRL_IRQ => InterruptHandler<USB>;
});

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let peripherals = embassy_rp::init(Default::default());
    let driver = Driver::new(peripherals.USB, Irqs);
    // Development-only IDs from the Embassy USB serial example.
    let mut config = embassy_usb::Config::new(0xc0de, 0xcafe);
    config.product = Some("Harp Pico");

    let mut configuration_descriptor = [0; 128];
    let mut bos_descriptor = [0; 32];
    let mut control_buffer = [0; PACKET_SIZE];
    let mut cdc_state = State::new();
    let deconfigured = Deconfigured::new();
    let mut configuration_handler = ConfigurationHandler(&deconfigured);
    let mut builder = embassy_usb::Builder::new(
        driver,
        config,
        &mut configuration_descriptor,
        &mut bos_descriptor,
        &mut [],
        &mut control_buffer,
    );
    let cdc = CdcAcmClass::new(&mut builder, &mut cdc_state, PACKET_SIZE as u16);
    builder.handler(&mut configuration_handler);
    let mut usb = builder.build();

    join(usb.run(), serve(cdc, &deconfigured)).await;
}

async fn serve<'d>(cdc: CdcAcmClass<'d, UsbDriver<'d>>, deconfigured: &Deconfigured) {
    let (mut sender, mut receiver, control) = cdc.split_with_control();
    let mut device = Device::new(now_us());

    'connections: loop {
        receiver.wait_connection().await;
        deconfigured.reset();
        // A serial close does not reset the USB endpoints. Drain queued OUT
        // packets while DTR is low so they cannot become new commands.
        let mut discard = [0; PACKET_SIZE];
        while !control.dtr() {
            let ready = wait_for_dtr(&control, true);
            let read = receiver.read_packet(&mut discard);
            match select(deconfigured.wait(), select(ready, read)).await {
                Either::Second(Either::First(())) => break,
                Either::Second(Either::Second(Ok(_))) => continue,
                _ => continue 'connections,
            }
        }
        // The HAL may keep waiting after endpoint disable. Monitor USB state
        // even during backpressure. Packet I/O commits in its final poll.
        let _ = select(
            select(wait_for_dtr(&control, false), deconfigured.wait()),
            serve_connection(&mut device, &mut sender, &mut receiver),
        )
        .await;
        device.disconnect();
    }
}

async fn wait_for_dtr(control: &ControlChanged<'_>, asserted: bool) {
    while control.dtr() != asserted {
        control.control_changed().await;
    }
}

async fn serve_connection<'d>(
    device: &mut Device,
    sender: &mut Sender<'d, UsbDriver<'d>>,
    receiver: &mut Receiver<'d, UsbDriver<'d>>,
) -> Result<(), EndpointError> {
    let mut input = [0; PACKET_SIZE];
    loop {
        send_periodic(device, sender).await?;
        let Either::First(read) =
            select(receiver.read_packet(&mut input), Timer::after_millis(10)).await
        else {
            continue;
        };

        for &byte in &input[..read?] {
            let response = device.receive(byte, now_us());
            let replied = response.is_some();
            if let Some(frame) = response {
                write_frame(sender, frame).await?;
            }
            if let Some(action) = device.take_action() {
                if replied {
                    // The single-buffered IN endpoint accepts this ZLP only
                    // after the host has acknowledged the previous packet.
                    sender.write_packet(&[]).await?;
                }
                reset(action);
            }
            if replied {
                while let Some(frame) = device.next_dump(now_us()) {
                    write_frame(sender, frame).await?;
                }
                send_periodic(device, sender).await?;
            }
        }
    }
}

async fn send_periodic<'d>(
    device: &mut Device,
    sender: &mut Sender<'d, UsbDriver<'d>>,
) -> Result<(), EndpointError> {
    if let Some(frame) = device.periodic(now_us()) {
        write_frame(sender, frame).await?;
    }
    Ok(())
}

async fn write_frame<'d>(
    sender: &mut Sender<'d, UsbDriver<'d>>,
    frame: &[u8],
) -> Result<(), EndpointError> {
    for chunk in frame.chunks(PACKET_SIZE) {
        sender.write_packet(chunk).await?;
    }
    if frame.len().is_multiple_of(PACKET_SIZE) {
        sender.write_packet(&[]).await?;
    }
    Ok(())
}

fn now_us() -> u64 {
    Instant::now().as_micros()
}

fn reset(action: Action) -> ! {
    match action {
        Action::Reboot => SCB::sys_reset(),
        Action::Bootloader => {
            embassy_rp::rom_data::reset_to_usb_boot(0, 0);
            SCB::sys_reset();
        }
    }
}
