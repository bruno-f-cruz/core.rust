//! Ordinary frame encoding with the proposed scheduled cancellation flag.

use crate::{Error, Frame, MIN_FRAME_LEN, checksum, decode_prefix};

pub const FLAG: u8 = 0x20;

pub fn decode(input: &[u8], scratch: &mut [u8]) -> Result<usize, Error> {
    let length = usize::from(*input.get(1).ok_or(Error::Incomplete { needed: 2 })?) + 2;
    if length < MIN_FRAME_LEN {
        return Err(Error::InvalidLength(input[1]));
    }
    let frame = input
        .get(..length)
        .ok_or(Error::Incomplete { needed: length })?;
    if frame[0] & FLAG == 0 {
        return Err(Error::InvalidMessageType(frame[0]));
    }
    let actual = frame[length - 1];
    let expected = checksum(&frame[..length - 1]);
    if actual != expected {
        return Err(Error::Checksum { expected, actual });
    }
    let scratch = scratch
        .get_mut(..length)
        .ok_or(Error::OutputTooShort { needed: length })?;
    scratch.copy_from_slice(frame);
    scratch[0] &= !FLAG;
    scratch[length - 1] = actual.wrapping_sub(FLAG);
    decode_prefix(scratch)?;
    Ok(length)
}

pub fn encode(frame: &Frame<'_>, output: &mut [u8]) -> Result<usize, Error> {
    let size = frame.encode(output)?;
    output[0] |= FLAG;
    output[size - 1] = output[size - 1].wrapping_add(FLAG);
    Ok(size)
}
