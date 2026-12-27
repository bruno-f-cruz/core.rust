use harp_protocol::PayloadType;

/// A supported Harp scalar or fixed-size array of that scalar.
///
/// Supported primitives are the unsigned and signed 8/16/32/64-bit integers
/// and `f32`. Array lengths are checked when the register table is validated.
// Shape operations require slices that the dispatcher has already validated.
#[allow(private_bounds)]
pub trait RegisterValue: Shape {}

impl<T: Shape> RegisterValue for T {}

pub(crate) trait Shape: Sized {
    const TYPE: PayloadType;
    const COUNT: usize;

    fn decode(bytes: &[u8]) -> Self;
    fn encode(self, bytes: &mut [u8]);
}

trait Element: Sized {
    const TYPE: PayloadType;

    fn decode_element(bytes: &[u8]) -> Self;
    fn encode_element(self, bytes: &mut [u8]);
}

macro_rules! element {
    ($ty:ty, $wire_type:ident) => {
        impl Element for $ty {
            const TYPE: PayloadType = PayloadType::$wire_type;

            fn decode_element(bytes: &[u8]) -> Self {
                Self::from_le_bytes(bytes.try_into().expect("validated element width"))
            }

            fn encode_element(self, bytes: &mut [u8]) {
                bytes.copy_from_slice(&self.to_le_bytes());
            }
        }
    };
}

element!(u8, U8);
element!(u16, U16);
element!(u32, U32);
element!(u64, U64);
element!(i8, S8);
element!(i16, S16);
element!(i32, S32);
element!(i64, S64);
element!(f32, F32);

impl<T: Element> Shape for T {
    const TYPE: PayloadType = T::TYPE;
    const COUNT: usize = 1;

    fn decode(bytes: &[u8]) -> Self {
        T::decode_element(bytes)
    }

    fn encode(self, bytes: &mut [u8]) {
        self.encode_element(bytes);
    }
}

impl<T: Element, const N: usize> Shape for [T; N] {
    const TYPE: PayloadType = T::TYPE;
    const COUNT: usize = N;

    fn decode(bytes: &[u8]) -> Self {
        let width = T::TYPE.width();
        core::array::from_fn(|index| T::decode_element(&bytes[index * width..(index + 1) * width]))
    }

    fn encode(self, bytes: &mut [u8]) {
        for (element, output) in self
            .into_iter()
            .zip(bytes.chunks_exact_mut(T::TYPE.width()))
        {
            element.encode_element(output);
        }
    }
}
