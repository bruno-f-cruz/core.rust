//! Read-only Harp identity and version registers at addresses 0–7, 16, 17
//! and 19, plus the reserved address 15, which always reads zero for older
//! controllers that expect a timestamp offset. The deprecated serial number
//! belongs to the writable register set because its fixed-value fallback also
//! accepts writes.
//!
//! Implement [`HasIdentity`] on the state shared by the dispatcher and the
//! application. Combine these definitions with application registers in
//! one dispatcher table.
//!
//! ```
//! use harp_device::identity::{self, HasIdentity, Identity, SemanticVersion, Version};
//! use harp_device::{Applied, Dispatcher, Handlers, Register, Response};
//! use harp_protocol::{Timestamp, decode_prefix};
//!
//! struct Device<'a> {
//!     identity: &'a Identity,
//!     limit: u8,
//! }
//!
//! impl HasIdentity for Device<'_> {
//!     fn identity(&self) -> &Identity {
//!         &self.identity
//!     }
//! }
//!
//! fn read_limit(device: &mut Device<'_>) -> Applied<u8> {
//!     device.limit.into()
//! }
//!
//! let version = Version::new(
//!     SemanticVersion::new(2, 0, 0),
//!     SemanticVersion::new(1, 0, 3),
//!     SemanticVersion::new(1, 2, 0),
//!     *b"DEV",
//! );
//! let identity = Identity::new(0, version);
//! let mut device = Device { identity: &identity, limit: 60 };
//! let handlers = Handlers::new(Some(read_limit), None);
//! let mut definitions = identity::registers()
//!     .into_iter()
//!     .chain([Register::new(32, &handlers)]);
//! let registers: [_; identity::REGISTER_COUNT + 1] =
//!     core::array::from_fn(|_| definitions.next().unwrap());
//! let dispatcher = Dispatcher::new(&registers).unwrap();
//! let (request, _) = decode_prefix(&[1, 4, 0, 255, 2, 6]).unwrap();
//! let mut output = [0; 14];
//! let now = || Timestamp { seconds: 14, ticks: 1 };
//! let reply = dispatcher.dispatch(request, &mut device, now, false, &mut output);
//! let Response::Reply(bytes) = reply.unwrap() else { unreachable!() };
//! let (frame, _) = decode_prefix(bytes).unwrap();
//! assert_eq!(frame.payload.as_bytes(), &[0, 0]);
//! ```

use crate::{Handlers, Register};

/// A Harp component version encoded as three bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticVersion {
    pub major: u8,
    pub minor: u8,
    pub patch: u8,
}

impl SemanticVersion {
    pub const fn new(major: u8, minor: u8, patch: u8) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    const fn to_bytes(self) -> [u8; 3] {
        [self.major, self.minor, self.patch]
    }
}

/// Device metadata encoded in the 32-byte `R_VERSION` register.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    /// The major and minor components match `protocolVersion` in `device.yml`.
    pub protocol: SemanticVersion,
    /// The major and minor components match `version` in `device.yml`.
    pub firmware: SemanticVersion,
    pub hardware: SemanticVersion,
    /// The three-character code of the Harp core targeted by the firmware.
    pub core_id: [u8; 3],
    /// The SHA-1 digest of `device.yml`, or all zeros when unavailable.
    pub interface_hash: [u8; 20],
}

impl Version {
    /// Creates version metadata with an all-zero interface hash.
    pub const fn new(
        protocol: SemanticVersion,
        firmware: SemanticVersion,
        hardware: SemanticVersion,
        core_id: [u8; 3],
    ) -> Self {
        Self {
            protocol,
            firmware,
            hardware,
            core_id,
            interface_hash: [0; 20],
        }
    }

    /// Encodes the fields in their Harp register order.
    pub fn to_bytes(self) -> [u8; 32] {
        let mut bytes = [0; 32];
        bytes[0..3].copy_from_slice(&self.protocol.to_bytes());
        bytes[3..6].copy_from_slice(&self.firmware.to_bytes());
        bytes[6..9].copy_from_slice(&self.hardware.to_bytes());
        bytes[9..12].copy_from_slice(&self.core_id);
        bytes[12..32].copy_from_slice(&self.interface_hash);
        bytes
    }
}

/// The device-supplied values backing the read-only identity registers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    /// The allocated device identity class, or zero for an unallocated class.
    pub who_am_i: u16,
    /// The legacy assembly version, or zero when unused.
    pub assembly_version: u8,
    /// A persistent byte sequence unique within the identity class, or all zeros.
    pub uid: [u8; 16],
    /// A byte sequence identifying the firmware build, or all zeros.
    pub tag: [u8; 8],
    /// The protocol, firmware, hardware and core versions.
    pub version: Version,
}

impl Identity {
    /// Creates identity metadata with zero-valued assembly version, UID and tag.
    pub const fn new(who_am_i: u16, version: Version) -> Self {
        Self {
            who_am_i,
            assembly_version: 0,
            uid: [0; 16],
            tag: [0; 8],
            version,
        }
    }
}

/// Provides the identity metadata of a device state.
pub trait HasIdentity {
    /// The values reported by the identity registers.
    fn identity(&self) -> &Identity;
}

impl HasIdentity for Identity {
    fn identity(&self) -> &Identity {
        self
    }
}

/// The number of register definitions returned by [`registers`].
pub const REGISTER_COUNT: usize = 12;

/// Defines the read-only identity registers in ascending address order.
/// The legacy hardware, core and firmware version bytes mirror `R_VERSION`.
pub const fn registers<'a, D: HasIdentity>() -> [Register<'a, D>; REGISTER_COUNT] {
    macro_rules! read_identity {
        ($address:literal, $($field:tt)+) => {
            Register::new($address, const {
                &Handlers::new(
                    Some(|device: &mut D| device.identity().$($field)+.into()),
                    None,
                )
            })
        };
    }

    [
        read_identity!(0, who_am_i),
        read_identity!(1, version.hardware.major),
        read_identity!(2, version.hardware.minor),
        read_identity!(3, assembly_version),
        read_identity!(4, version.protocol.major),
        read_identity!(5, version.protocol.minor),
        read_identity!(6, version.firmware.major),
        read_identity!(7, version.firmware.minor),
        Register::new(
            15,
            const { &Handlers::new(Some(|_: &mut D| 0u8.into()), None) },
        ),
        read_identity!(16, uid),
        read_identity!(17, tag),
        read_identity!(19, version.to_bytes()),
    ]
}

#[cfg(test)]
mod tests;
