#![no_std]

use core::cell::RefCell;
use cortex_m::peripheral::SCB;
use embassy_futures::join::join;
use embassy_futures::select::{Either, select};
#[cfg(not(feature = "rtic"))]
use embassy_rp::bind_interrupts;
#[cfg(not(feature = "rtic"))]
use embassy_rp::interrupt::{Interrupt, InterruptExt, Priority};
use embassy_rp::peripherals::USB;
#[cfg(not(feature = "rtic"))]
use embassy_rp::peripherals::{PIN_5, UART1};
use embassy_rp::usb::Driver;
#[cfg(not(feature = "rtic"))]
use embassy_rp::usb::InterruptHandler;
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::{Instant, Timer};
use embassy_usb::class::cdc_acm::{CdcAcmClass, ControlChanged, Receiver, Sender, State};
use embassy_usb::driver::EndpointError;
#[cfg(not(feature = "rtic"))]
use harp_device::runtime::Events;
use harp_device::runtime::{Action, Application, Device};
use harp_protocol::MAX_FRAME_LEN;

mod sync;

#[cfg(feature = "rtic")]
pub use sync::Receiver as SyncReceiver;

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

#[cfg(not(feature = "rtic"))]
bind_interrupts!(struct Irqs {
    USBCTRL_IRQ => InterruptHandler<USB>;
});

/// Drive the clock receiver, USB transport and a periodic application callback.
/// Keep the callback bounded. Its interval is a minimum wait between polls.
#[cfg(not(feature = "rtic"))]
pub async fn run_synced<A: Application>(
    usb: embassy_rp::Peri<'static, USB>,
    uart: embassy_rp::Peri<'static, UART1>,
    rx: embassy_rp::Peri<'static, PIN_5>,
    interval_us: u64,
    mut service: impl FnMut(&mut A, &mut Events<'_, A::Message>),
) {
    let device = RefCell::new(Device::<A>::new(now_us()));
    let _receiver = sync::Receiver::new(uart, rx);
    let hardware = async {
        loop {
            let mut device = device.borrow_mut();
            let now = sync::snapshot(&mut device);
            device.service(now, &mut service);
            drop(device);
            Timer::after_micros(interval_us).await;
        }
    };
    join(hardware, run(usb, &device)).await;
}

/// Run the CDC link while the application services its hardware concurrently.
/// No device borrow is held across USB I/O.
#[cfg(not(feature = "rtic"))]
pub async fn run<A: Application>(usb: embassy_rp::Peri<'static, USB>, device: &RefCell<Device<A>>) {
    Interrupt::USBCTRL_IRQ.set_priority(Priority::P1);
    run_usb(Driver::new(usb, Irqs), device).await;
}

/// Access a device briefly between transport awaits.
pub trait DeviceAccess<A: Application> {
    fn with<R>(&mut self, f: impl FnOnce(&mut Device<A>) -> R) -> R;
}

impl<A: Application> DeviceAccess<A> for &RefCell<Device<A>> {
    fn with<R>(&mut self, f: impl FnOnce(&mut Device<A>) -> R) -> R {
        f(&mut self.borrow_mut())
    }
}

/// Apply the latest pending Harp clock capture before reading the counter.
pub fn synchronize_now<A: Application>(device: &mut Device<A>) -> u64 {
    sync::snapshot(device)
}

/// Run the Harp CDC transport with a USB driver initialized by the caller.
pub async fn run_usb<A: Application>(driver: Driver<'static, USB>, device: &RefCell<Device<A>>) {
    run_usb_with(driver, device).await;
}

/// Run the CDC link with short exclusive access to a scheduler-owned device.
pub async fn run_usb_with<A: Application>(
    driver: Driver<'static, USB>,
    mut device: impl DeviceAccess<A>,
) {
    // Development-only IDs from the Embassy USB serial example.
    let mut config = embassy_usb::Config::new(0xc0de, 0xcafe);
    config.product = Some(A::NAME);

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

    join(usb.run(), serve(cdc, &deconfigured, &mut device)).await;
}

async fn serve<'d, A: Application>(
    cdc: CdcAcmClass<'d, UsbDriver<'d>>,
    deconfigured: &Deconfigured,
    device: &mut impl DeviceAccess<A>,
) {
    let (mut sender, mut receiver, control) = cdc.split_with_control();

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
                Either::Second(Either::Second(Ok(_))) => {
                    #[cfg(feature = "rtic")]
                    embassy_futures::yield_now().await;
                    continue;
                }
                _ => continue 'connections,
            }
        }
        // The HAL may keep waiting after endpoint disable. Monitor USB state
        // even during backpressure. Packet I/O commits in its final poll.
        let _ = select(
            select(wait_for_dtr(&control, false), deconfigured.wait()),
            serve_connection(device, &mut sender, &mut receiver),
        )
        .await;
        device.with(|device| {
            let now = sync::snapshot(device);
            device.disconnect_at(now);
        });
    }
}

async fn wait_for_dtr(control: &ControlChanged<'_>, asserted: bool) {
    while control.dtr() != asserted {
        control.control_changed().await;
    }
}

async fn serve_connection<'d, A: Application>(
    device: &mut impl DeviceAccess<A>,
    sender: &mut Sender<'d, UsbDriver<'d>>,
    receiver: &mut Receiver<'d, UsbDriver<'d>>,
) -> Result<(), EndpointError> {
    let mut input = [0; PACKET_SIZE];
    let mut output = [0; MAX_FRAME_LEN];
    loop {
        let len = device.with(|device| {
            let now = sync::snapshot(device);
            copy_frame(device.periodic(now), &mut output)
        });
        if len > 0 {
            write_frame(sender, &output[..len]).await?;
        }
        // Limit each batch so continuous events cannot starve commands.
        for _ in 0..8 {
            let len = device.with(|device| copy_frame(device.next_event(now_us()), &mut output));
            if len == 0 {
                break;
            }
            write_frame(sender, &output[..len]).await?;
        }
        let Either::First(read) =
            select(receiver.read_packet(&mut input), Timer::after_micros(200)).await
        else {
            continue;
        };

        for &byte in &input[..read?] {
            let len = device.with(|device| {
                let now = sync::snapshot(device);
                copy_frame(device.receive(byte, now), &mut output)
            });
            let replied = len > 0;
            if replied {
                write_frame(sender, &output[..len]).await?;
            }
            let action = device.with(Device::take_action);
            if let Some(action) = action {
                if replied {
                    // The single-buffered IN endpoint accepts this ZLP only
                    // after the host has acknowledged the previous packet.
                    sender.write_packet(&[]).await?;
                }
                reset(action);
            }
            if replied {
                loop {
                    let len = device.with(|device| {
                        let now = sync::snapshot(device);
                        copy_frame(device.next_dump(now), &mut output)
                    });
                    if len == 0 {
                        break;
                    }
                    write_frame(sender, &output[..len]).await?;
                    #[cfg(feature = "rtic")]
                    embassy_futures::yield_now().await;
                }
            }
        }
        #[cfg(feature = "rtic")]
        embassy_futures::yield_now().await;
    }
}

fn copy_frame(frame: Option<&[u8]>, output: &mut [u8; MAX_FRAME_LEN]) -> usize {
    let bytes = frame.unwrap_or_default();
    output[..bytes.len()].copy_from_slice(bytes);
    bytes.len()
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
