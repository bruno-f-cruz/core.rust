//! Reset, device name, and legacy serial-number registers.
//!
//! Persistence implementations must make each operation atomic across power loss,
//! including any non-volatile application registers managed by the device. An
//! error must leave the previous committed snapshot available. The caller must
//! complete (or intentionally suppress) the reply before executing an action
//! returned by [`Settings::take_action`].

use crate::{Applied, Handlers, Register};

/// The size of `R_DEVICE_NAME` in bytes. Shorter names end with zeros.
pub const NAME_LENGTH: usize = 25;
/// The number of register definitions returned by [`registers`].
pub const REGISTER_COUNT: usize = 3;
/// `R_RESET_DEV` bit: restore the defaults and reboot.
pub const RST_DEF: u8 = 1;
/// `R_RESET_DEV` bit: reboot with the saved values.
pub const RST_EE: u8 = 2;
/// `R_RESET_DEV` bit: save the current values and reboot.
pub const SAVE: u8 = 4;
/// `R_RESET_DEV` bit: restore the default device name and reboot.
pub const NAME_TO_DEFAULT: u8 = 8;
/// `R_RESET_DEV` bit: enter the bootloader.
pub const UPDATE_FIRMWARE: u8 = 32;
/// `R_RESET_DEV` read-only bit: the device started with its defaults.
pub const BOOT_DEF: u8 = 64;
/// `R_RESET_DEV` read-only bit: the device started with saved values.
pub const BOOT_EE: u8 = 128;

/// Persistent core values. Storage also owns persistence of application registers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub name: [u8; NAME_LENGTH],
    /// The legacy serial number.
    pub serial: u16,
}

/// Atomic persistent storage, including the device's non-volatile application state.
/// `load` returns `None` when the boot option is defaults. `save` commits the
/// provided core values and current non-volatile application values together;
/// `erase` restores defaults as the permanent boot option. Implementations must
/// retain the previous committed state on failure or interrupted operations.
pub trait Storage {
    type Error;
    /// Read the committed values, or `None` to start with defaults.
    fn load(&mut self) -> Result<Option<Snapshot>, Self::Error>;
    /// Commit core and application values together.
    fn save(&mut self, snapshot: Snapshot) -> Result<(), Self::Error>;
    /// Commit core metadata while preserving previously stored application values.
    fn save_core(&mut self, snapshot: Snapshot) -> Result<(), Self::Error>;
    /// Make the defaults the permanent boot option.
    fn erase(&mut self) -> Result<(), Self::Error>;
    /// Whether values can be saved. If not, requests to save are rejected.
    fn available(&self) -> bool {
        true
    }
}

/// Fixed-value fallback for devices without non-volatile storage.
pub struct NoStorage;
impl Storage for NoStorage {
    type Error = ();
    fn load(&mut self) -> Result<Option<Snapshot>, ()> {
        Ok(None)
    }
    fn save_core(&mut self, _: Snapshot) -> Result<(), ()> {
        Err(())
    }
    fn save(&mut self, _: Snapshot) -> Result<(), ()> {
        Err(())
    }
    fn erase(&mut self) -> Result<(), ()> {
        Ok(())
    }
    fn available(&self) -> bool {
        false
    }
}

/// Action to perform only after the reply has been transmitted (or muted).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Reboot,
    FirmwareUpdate,
}

/// The reset, name and serial number registers, with their storage.
pub struct Settings<S: Storage = NoStorage> {
    storage: S,
    defaults: Snapshot,
    current: Snapshot,
    boot: u8,
    serial_unlocked: bool,
    serial_writable: bool,
    action: Option<Action>,
}

impl Settings<NoStorage> {
    /// Fixed device name and serial, with no writable persistent storage.
    pub const fn fixed(name: [u8; NAME_LENGTH], serial: u16) -> Self {
        let defaults = Snapshot { name, serial };
        Self {
            storage: NoStorage,
            defaults,
            current: defaults,
            boot: BOOT_DEF,
            serial_unlocked: false,
            serial_writable: false,
            action: None,
        }
    }
}

impl<S: Storage> Settings<S> {
    /// Load the committed boot snapshot. The storage implementation also restores
    /// application registers during `load`. Errors are returned to the caller.
    pub fn load(
        mut storage: S,
        defaults: Snapshot,
        serial_writable: bool,
    ) -> Result<Self, S::Error> {
        let loaded = storage.load()?;
        Ok(Self {
            storage,
            defaults,
            current: loaded.unwrap_or(defaults),
            boot: if loaded.is_some() { BOOT_EE } else { BOOT_DEF },
            serial_unlocked: false,
            serial_writable,
            action: None,
        })
    }

    /// The action requested by the last reset write, if any. Taking clears it.
    pub fn take_action(&mut self) -> Option<Action> {
        self.action.take()
    }
    /// The current name and serial number.
    pub fn snapshot(&self) -> Snapshot {
        self.current
    }
    /// The storage passed to [`Self::load`].
    pub fn storage(&self) -> &S {
        &self.storage
    }
    /// The storage passed to [`Self::load`].
    pub fn storage_mut(&mut self) -> &mut S {
        &mut self.storage
    }

    fn reset(&mut self, value: u8) -> Applied<u8> {
        if value & (BOOT_DEF | BOOT_EE) != 0
            || (!self.storage.available() && value & (RST_EE | SAVE) != 0)
        {
            return Applied::error();
        }
        // Reject ambiguous combinations rather than partially applying commands.
        let commands = value & (RST_DEF | RST_EE | SAVE | NAME_TO_DEFAULT | UPDATE_FIRMWARE);
        if commands.count_ones() > 1 {
            return Applied::error();
        }
        let result = match commands {
            RST_DEF => self.storage.erase(),
            SAVE => self.storage.save(self.current),
            NAME_TO_DEFAULT if self.storage.available() => {
                let mut next = self.current;
                next.name = self.defaults.name;
                self.storage.save_core(next)
            }
            _ => Ok(()),
        };
        if result.is_err() {
            return Applied::error();
        }
        if commands != 0 {
            self.action = Some(if commands == UPDATE_FIRMWARE {
                Action::FirmwareUpdate
            } else {
                Action::Reboot
            });
        }
        value.into()
    }

    fn write_name(&mut self, name: [u8; NAME_LENGTH]) -> Applied<[u8; NAME_LENGTH]> {
        if !self.storage.available() {
            return self.defaults.name.into();
        }
        let mut next = self.current;
        next.name = name;
        if self.storage.save_core(next).is_err() {
            return Applied::error();
        }
        self.current = next;
        self.action = Some(Action::Reboot);
        name.into()
    }

    fn write_serial(&mut self, serial: u16) -> Applied<u16> {
        if !self.serial_writable || !self.storage.available() {
            return self.current.serial.into();
        }
        if !self.serial_unlocked {
            self.serial_unlocked = serial == u16::MAX;
            return self.current.serial.into();
        }
        self.serial_unlocked = false;
        let mut next = self.current;
        next.serial = serial;
        if self.storage.save_core(next).is_err() {
            return Applied::error();
        }
        self.current = next;
        self.action = Some(Action::Reboot);
        serial.into()
    }
}

/// Supplies the settings of a device state.
pub trait HasSettings {
    /// The kind of storage behind the settings.
    type Storage: Storage;
    /// The settings used by [`registers`].
    fn settings(&mut self) -> &mut Settings<Self::Storage>;
}
impl<S: Storage> HasSettings for Settings<S> {
    type Storage = S;
    fn settings(&mut self) -> &mut Self {
        self
    }
}

/// Defines `R_RESET_DEV`, `R_DEVICE_NAME` and `R_SERIAL_NUMBER`.
pub const fn registers<'a, D: HasSettings>() -> [Register<'a, D>; REGISTER_COUNT] {
    [
        Register::new(
            11,
            const {
                &Handlers::new(
                    Some(|d: &mut D| d.settings().boot.into()),
                    Some(|d: &mut D, v| d.settings().reset(v)),
                )
            },
        ),
        Register::new(
            12,
            const {
                &Handlers::new(
                    Some(|d: &mut D| d.settings().current.name.into()),
                    Some(|d: &mut D, v| d.settings().write_name(v)),
                )
            },
        ),
        Register::new(
            13,
            const {
                &Handlers::new(
                    Some(|d: &mut D| d.settings().current.serial.into()),
                    Some(|d: &mut D, v| d.settings().write_serial(v)),
                )
            },
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FakeStorage {
        committed: Option<Snapshot>,
        interrupt: bool,
        application: u8,
        saved: u8,
    }
    impl Storage for FakeStorage {
        type Error = ();
        fn load(&mut self) -> Result<Option<Snapshot>, ()> {
            Ok(self.committed)
        }
        fn save(&mut self, value: Snapshot) -> Result<(), ()> {
            self.save_core(value)?;
            self.saved = self.application;
            Ok(())
        }
        fn save_core(&mut self, value: Snapshot) -> Result<(), ()> {
            // Model an interruption after staging, before the atomic commit.
            let staged = value;
            if self.interrupt {
                return Err(());
            }
            self.committed = Some(staged);
            Ok(())
        }
        fn erase(&mut self) -> Result<(), ()> {
            if self.interrupt {
                return Err(());
            }
            self.committed = None;
            Ok(())
        }
    }
    fn defaults() -> Snapshot {
        Snapshot {
            name: [0; NAME_LENGTH],
            serial: 7,
        }
    }

    #[test]
    fn fixed_values_and_deferred_actions() {
        let mut state = Settings::fixed([1; NAME_LENGTH], 42);
        state.write_name([2; NAME_LENGTH]);
        state.write_serial(99);
        assert_eq!(
            state.snapshot(),
            Snapshot {
                name: [1; NAME_LENGTH],
                serial: 42
            }
        );
        state.reset(SAVE);
        assert_eq!(state.take_action(), None);
        state.reset(UPDATE_FIRMWARE);
        assert_eq!(state.take_action(), Some(Action::FirmwareUpdate));
        assert_eq!(state.take_action(), None);
        state.reset(RST_DEF);
        assert_eq!(state.take_action(), Some(Action::Reboot));
    }

    #[test]
    fn interruption_preserves_committed_values_and_does_not_reboot() {
        let previous = Snapshot {
            name: [3; NAME_LENGTH],
            serial: 9,
        };
        let store = FakeStorage {
            committed: Some(previous),
            interrupt: true,
            ..FakeStorage::default()
        };
        let mut state = Settings::load(store, defaults(), true).unwrap();
        assert_eq!(state.boot, BOOT_EE);
        state.write_name([4; NAME_LENGTH]);
        assert_eq!(state.snapshot(), previous);
        assert_eq!(state.take_action(), None);
        state.reset(RST_DEF);
        assert_eq!(state.take_action(), None);
        let rebooted = Settings::load(state.storage, defaults(), true).unwrap();
        assert_eq!(rebooted.snapshot(), previous);
    }

    #[test]
    fn writes_commit_and_serial_requires_unlock() {
        let mut state = Settings::load(FakeStorage::default(), defaults(), true).unwrap();
        state.storage_mut().application = 5;
        state.reset(SAVE);
        assert_eq!(state.take_action(), Some(Action::Reboot));
        state.storage_mut().application = 6;
        assert_eq!(state.write_serial(123).value, Some(7));
        assert_eq!(state.snapshot().serial, 7);
        state.write_serial(u16::MAX);
        assert_eq!(state.take_action(), None);
        state.write_serial(123);
        assert_eq!(state.take_action(), Some(Action::Reboot));
        let mut rebooted = Settings::load(state.storage, defaults(), true).unwrap();
        assert_eq!(rebooted.snapshot().serial, 123);
        rebooted.write_name([8; NAME_LENGTH]);
        assert_eq!(rebooted.take_action(), Some(Action::Reboot));
        rebooted.reset(NAME_TO_DEFAULT);
        let rebooted = Settings::load(rebooted.storage, defaults(), true).unwrap();
        assert_eq!(rebooted.storage().saved, 5);
        assert_eq!(rebooted.snapshot().name, defaults().name);
        assert_eq!(rebooted.snapshot().serial, 123);
    }
}
