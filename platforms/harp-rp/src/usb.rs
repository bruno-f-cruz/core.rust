use harp_device::runtime::{Action, Application};
use harp_protocol::MAX_FRAME_LEN;
use usb_device::class_prelude::{ControlIn, ControlOut, DescriptorWriter, UsbClass, control};
use usb_device::prelude::{
    StringDescriptors, UsbDevice, UsbDeviceBuilder, UsbDeviceState, UsbVidPid,
};
use usbd_serial::{CdcAcmClass, USB_CLASS_CDC};

use crate::{DeviceAccess, UsbBus, UsbBusAllocator, sync};

const PACKET_SIZE: usize = 64;

// Drain one queued OUT packet while the control transfer is still pending.
struct Serial<'a>(CdcAcmClass<'a, UsbBus>);

impl UsbClass<UsbBus> for Serial<'_> {
    fn get_configuration_descriptors(
        &self,
        writer: &mut DescriptorWriter,
    ) -> usb_device::Result<()> {
        self.0.get_configuration_descriptors(writer)
    }

    fn reset(&mut self) {
        self.0.reset();
    }

    fn control_in(&mut self, transfer: ControlIn<UsbBus>) {
        self.0.control_in(transfer);
    }

    fn control_out(&mut self, transfer: ControlOut<UsbBus>) {
        const SET_CONTROL_LINE_STATE: u8 = 0x22;
        let request = transfer.request();
        if !self.0.dtr()
            && request.request_type == control::RequestType::Class
            && request.recipient == control::Recipient::Interface
            && request.request == SET_CONTROL_LINE_STATE
            && request.value & 1 != 0
        {
            let _ = self.0.read_packet(&mut [0; PACKET_SIZE]);
        }
        self.0.control_out(transfer);
    }
}

/// Cooperative Harp CDC transport for a caller-owned USB bus.
///
/// Poll from one task at least every 10 ms while connected, and always when
/// the device has a clock or time code output. Shorter intervals reduce latency
/// for USB transactions and scheduled Harp events.
/// Use periodic polling since unread OUT packets can hold the USB IRQ asserted
/// during transmit backpressure.
pub struct UsbTransport<'a> {
    usb: UsbDevice<'a, UsbBus>,
    cdc: Serial<'a>,
    connected: bool,
    input: [u8; PACKET_SIZE],
    input_start: usize,
    input_end: usize,
    output: [u8; MAX_FRAME_LEN],
    output_start: usize,
    output_end: usize,
    dump: bool,
    action: Option<Action>,
}

impl<'a> UsbTransport<'a> {
    /// Create the USB serial port. Its product name is [`Application::NAME`].
    ///
    /// The USB IDs are C0DE:CAFE, for development only.
    pub fn new<A: Application>(bus: &'a UsbBusAllocator<UsbBus>) -> Self {
        let cdc = Serial(CdcAcmClass::new(bus, PACKET_SIZE as u16));
        // Development-only IDs from the original fixture.
        let usb = UsbDeviceBuilder::new(bus, UsbVidPid(0xc0de, 0xcafe))
            .strings(&[StringDescriptors::default().product(A::NAME)])
            .expect("one USB string descriptor")
            .max_packet_size_0(PACKET_SIZE as u8)
            .expect("valid full-speed control packet size")
            .device_class(USB_CLASS_CDC)
            .build();

        Self {
            usb,
            cdc,
            connected: false,
            input: [0; PACKET_SIZE],
            input_start: 0,
            input_end: 0,
            output: [0; MAX_FRAME_LEN],
            output_start: 0,
            output_end: 0,
            dump: false,
            action: None,
        }
    }

    /// Make one bounded pass through control traffic and the Harp session.
    ///
    /// Process at most one input packet and submit at most one output packet.
    /// An action is ready after the host acknowledges the reply's final
    /// packet, or immediately if the reply was muted.
    pub fn poll<A: Application, const Q: usize>(
        &mut self,
        device: &mut impl DeviceAccess<A, Q>,
    ) -> Option<Action> {
        // Follow the clock input and supply the outputs' next frames even when
        // no host is connected or reading.
        device.with(|device| sync::snapshot(device));
        let _ = self.usb.poll(&mut [&mut self.cdc]);
        let state = self.usb.state();
        if state == UsbDeviceState::Suspend || suspend_pending() {
            // With VBUS forced, cable loss can look like suspend. Clear the
            // Harp session so an externally powered device returns to Standby.
            if self.connected {
                self.disconnect(device);
            }
            // An unread OUT packet can defer the HAL's suspend report.
            let _ = self.cdc.0.read_packet(&mut self.input);
            return None;
        }
        if state != UsbDeviceState::Configured || !self.cdc.0.dtr() {
            if self.connected {
                self.disconnect(device);
            }
            if state != UsbDeviceState::Configured {
                self.cdc.reset();
            }
            // DTR does not disable the endpoints. Drain stale OUT packets
            // while closed so they cannot become commands on the next open.
            let _ = self.cdc.0.read_packet(&mut self.input);
            return None;
        }
        self.connected = true;

        if self.output_end != 0 {
            self.write_pending();
            return None;
        }
        if self.action.is_some() {
            // The RP endpoint is single-buffered. Accepting this probe ZLP
            // proves the host acknowledged the last packet of the reply.
            return if self.cdc.0.write_packet(&[]).is_ok() {
                self.action.take()
            } else {
                None
            };
        }

        if self.dump {
            let len = device.with(|device| {
                let now = sync::snapshot(device);
                copy_frame(device.next_dump(now), &mut self.output)
            });
            self.dump = len != 0;
            if self.dump {
                self.output_end = len;
                self.write_pending();
                return None;
            }
        }

        let (len, action) = device.with(|device| {
            let now = sync::snapshot(device);
            let len = copy_frame(device.next_response(now), &mut self.output);
            (len, device.take_action())
        });
        if len != 0 {
            self.output_end = len;
            self.dump = true;
            self.action = action;
            self.write_pending();
            return None;
        }
        if action.is_some() {
            return action;
        }

        if self.input_start == self.input_end {
            let consumed_packet = self.input_end != 0;
            self.input_start = 0;
            self.input_end = 0;
            // Give due events a slot between input packets, even when the
            // host always has another packet waiting.
            if consumed_packet && self.send_event(device) {
                return None;
            }
            self.input_end = self.cdc.0.read_packet(&mut self.input).unwrap_or(0);
        }
        while self.input_start < self.input_end {
            let byte = self.input[self.input_start];
            self.input_start += 1;
            let (len, action) = device.with(|device| {
                let now = sync::snapshot(device);
                let len = copy_frame(device.receive(byte, now), &mut self.output);
                (len, device.take_action())
            });
            if len != 0 {
                self.output_end = len;
                self.dump = true;
                self.action = action;
                self.write_pending();
                return None;
            }
            if action.is_some() {
                return action;
            }
        }

        self.input_start = 0;
        self.input_end = 0;
        self.send_event(device);
        None
    }

    fn send_event<A: Application, const Q: usize>(
        &mut self,
        device: &mut impl DeviceAccess<A, Q>,
    ) -> bool {
        self.output_end = device.with(|device| {
            let now = sync::snapshot(device);
            let periodic = device.periodic(now);
            if periodic.is_some() {
                copy_frame(periodic, &mut self.output)
            } else {
                copy_frame(device.next_event(now), &mut self.output)
            }
        });
        if self.output_end == 0 {
            return false;
        }
        self.write_pending();
        true
    }

    fn write_pending(&mut self) {
        // If the last data packet was full, output_start reaches output_end
        // while the frame remains pending. The next packet is the required ZLP.
        let end = self.output_end.min(self.output_start + PACKET_SIZE);
        if let Ok(written) = self
            .cdc
            .0
            .write_packet(&self.output[self.output_start..end])
        {
            self.output_start += written;
            if self.output_start == self.output_end && written < PACKET_SIZE {
                self.output_start = 0;
                self.output_end = 0;
            }
        }
    }

    fn disconnect<A: Application, const Q: usize>(&mut self, device: &mut impl DeviceAccess<A, Q>) {
        self.connected = false;
        self.input_start = 0;
        self.input_end = 0;
        self.output_start = 0;
        self.output_end = 0;
        self.dump = false;
        self.action = None;
        device.with(|device| {
            let now = sync::snapshot(device);
            device.disconnect_at(now);
        });
    }
}

fn copy_frame(frame: Option<&[u8]>, output: &mut [u8; MAX_FRAME_LEN]) -> usize {
    let bytes = frame.unwrap_or_default();
    output[..bytes.len()].copy_from_slice(bytes);
    bytes.len()
}

fn suspend_pending() -> bool {
    // SAFETY: INTS is a read-only snapshot. Read it on the USB owner's task.
    #[cfg(feature = "rp2040")]
    let usb = unsafe { &*crate::hal::pac::USBCTRL_REGS::ptr() };
    #[cfg(feature = "rp2350")]
    let usb = unsafe { &*crate::hal::pac::USB::ptr() };
    usb.ints().read().dev_suspend().bit_is_set()
}
