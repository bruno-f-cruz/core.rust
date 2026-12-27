use harp_device::runtime::{Action, Application, Device};
use harp_protocol::MAX_FRAME_LEN;
use usb_device::class_prelude::*;
use usb_device::prelude::*;
use usbd_serial::{CdcAcmClass, USB_CLASS_CDC};

use crate::{DeviceAccess, UsbBus, sync};

const PACKET_SIZE: usize = 64;

/// Cooperative Harp CDC transport for a caller-owned USB bus.
///
/// Poll from one task at least every 10 ms while connected. Shorter intervals
/// reduce latency for USB transactions and scheduled Harp events.
pub struct UsbTransport<'a> {
    usb: UsbDevice<'a, UsbBus>,
    cdc: Cdc<'a>,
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
    pub fn new<A: Application>(bus: &'a UsbBusAllocator<UsbBus>) -> Self {
        let cdc = Cdc {
            class: CdcAcmClass::new(bus, PACKET_SIZE as u16),
            in_flight: false,
        };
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
    pub fn poll<A: Application>(&mut self, device: &mut impl DeviceAccess<A>) -> Option<Action> {
        self.usb.poll(&mut [&mut self.cdc]);
        let state = self.usb.state();
        if state == UsbDeviceState::Suspend {
            return None;
        }
        if state != UsbDeviceState::Configured || !self.cdc.class.dtr() {
            if self.connected {
                self.disconnect(device);
                if state != UsbDeviceState::Configured {
                    self.cdc.reset();
                }
            }
            if state == UsbDeviceState::Configured {
                // DTR does not disable the endpoints. Drain stale OUT packets
                // while closed so they cannot become commands on the next open.
                let _ = self.cdc.class.read_packet(&mut self.input);
            }
            return None;
        }
        self.connected = true;

        if self.cdc.in_flight {
            return None;
        }
        if self.output_end != 0 {
            self.write_pending();
            return None;
        }
        if let Some(action) = self.action.take() {
            return Some(action);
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

        if self.input_start == self.input_end {
            self.input_start = 0;
            self.input_end = self.cdc.class.read_packet(&mut self.input).unwrap_or(0);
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

        self.output_end = device.with(|device| {
            let now = sync::snapshot(device);
            let periodic = device.periodic(now);
            if periodic.is_some() {
                copy_frame(periodic, &mut self.output)
            } else {
                copy_frame(device.next_event(now), &mut self.output)
            }
        });
        if self.output_end != 0 {
            self.write_pending();
        }
        None
    }

    fn write_pending(&mut self) {
        // If the last data packet was full, output_start reaches output_end
        // while the frame remains pending. The next packet is the required ZLP.
        let end = self.output_end.min(self.output_start + PACKET_SIZE);
        if let Ok(written) = self
            .cdc
            .class
            .write_packet(&self.output[self.output_start..end])
        {
            self.cdc.in_flight = true;
            self.output_start += written;
            if self.output_start == self.output_end && written < PACKET_SIZE {
                self.output_start = 0;
                self.output_end = 0;
            }
        }
    }

    fn disconnect<A: Application>(&mut self, device: &mut impl DeviceAccess<A>) {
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

// Track bulk IN completion alongside the CDC driver's control state.
struct Cdc<'a> {
    class: CdcAcmClass<'a, UsbBus>,
    in_flight: bool,
}

impl UsbClass<UsbBus> for Cdc<'_> {
    fn get_configuration_descriptors(&self, writer: &mut DescriptorWriter) -> usb_device::Result<()> {
        self.class.get_configuration_descriptors(writer)
    }

    fn reset(&mut self) {
        self.class.reset();
        self.in_flight = false;
    }

    fn control_in(&mut self, transfer: ControlIn<UsbBus>) {
        self.class.control_in(transfer);
    }

    fn control_out(&mut self, transfer: ControlOut<UsbBus>) {
        self.class.control_out(transfer);
    }

    fn endpoint_in_complete(&mut self, address: EndpointAddress) {
        if address == self.class.write_ep().address() {
            self.in_flight = false;
        }
    }
}
