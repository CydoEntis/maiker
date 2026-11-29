//! A value of any serde type, made from its own shape with every field filled, so a test can
//! cover each variant of a message without a row being written for it.

use serde::de::value::Error;
use serde::de::{DeserializeSeed, Deserializer, EnumAccess, IntoDeserializer, MapAccess, SeqAccess, VariantAccess, Visitor};
use std::collections::BTreeMap;

/// Deep enough for every message; a type that holds itself stops here.
const DEEPEST: usize = 8;

/// Which variant of an enum to make, by the enum's name; the first one when it is not named.
pub type Picks = BTreeMap<&'static str, usize>;

pub fn sample<T: for<'a> serde::Deserialize<'a>>(picks: &Picks) -> Result<T, Error> {
    // An untagged enum does not say what it wants: ours read a list or text.
    T::deserialize(Sample { picks, depth: 0, unsaid_is_text: false })
        .or_else(|_| T::deserialize(Sample { picks, depth: 0, unsaid_is_text: true }))
}

/// The variant names of an enum, as serde hands them to whatever reads it.
pub fn variant_names<T: for<'a> serde::Deserialize<'a>>() -> &'static [&'static str] {
    let names = std::cell::Cell::new(&[][..]);
    let _ = T::deserialize(Names(&names));
    names.get()
}

#[derive(Clone, Copy)]
struct Sample<'p> {
    picks: &'p Picks,
    depth: usize,
    unsaid_is_text: bool,
}

impl Sample<'_> {
    fn deeper(self) -> Self {
        Sample { depth: self.depth + 1, ..self }
    }

    fn ends(self) -> bool {
        self.depth >= DEEPEST
    }
}

/// `left` more of the same, one after the other.
struct Run<'p> {
    of: Sample<'p>,
    left: usize,
}

impl<'de> SeqAccess<'de> for Run<'_> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, Error> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        seed.deserialize(self.of).map(Some)
    }
}

impl<'de> MapAccess<'de> for Run<'_> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Error> {
        self.next_element_seed(seed)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Error> {
        seed.deserialize(self.of)
    }
}

struct Pick<'p> {
    of: Sample<'p>,
    name: &'static str,
}

impl<'de, 'p> EnumAccess<'de> for Pick<'p> {
    type Error = Error;
    type Variant = Sample<'p>;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Sample<'p>), Error> {
        let name: serde::de::value::StrDeserializer<'_, Error> = self.name.into_deserializer();
        Ok((seed.deserialize(name)?, self.of))
    }
}

impl<'de> VariantAccess<'de> for Sample<'_> {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        Ok(())
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        seed.deserialize(self)
    }

    fn tuple_variant<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_seq(Run { of: self, left: len })
    }

    fn struct_variant<V: Visitor<'de>>(self, fields: &'static [&'static str], visitor: V) -> Result<V::Value, Error> {
        visitor.visit_seq(Run { of: self, left: fields.len() })
    }
}

macro_rules! numbers {
    ($($read:ident $visit:ident $kind:ty),*) => {$(
        fn $read<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            visitor.$visit(1 as $kind)
        }
    )*};
}

impl<'de> Deserializer<'de> for Sample<'_> {
    type Error = Error;

    numbers!(deserialize_i8 visit_i8 i8, deserialize_i16 visit_i16 i16, deserialize_i32 visit_i32 i32,
        deserialize_i64 visit_i64 i64, deserialize_u8 visit_u8 u8, deserialize_u16 visit_u16 u16,
        deserialize_u32 visit_u32 u32, deserialize_u64 visit_u64 u64, deserialize_f32 visit_f32 f32,
        deserialize_f64 visit_f64 f64);

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        if self.unsaid_is_text {
            return visitor.visit_str("x");
        }
        visitor.visit_seq(Run { of: self, left: 0 })
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_str("x")
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_str("x")
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_bool(true)
    }

    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_char('x')
    }

    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_bytes(b"x")
    }

    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_bytes(b"x")
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        if self.ends() { visitor.visit_none() } else { visitor.visit_some(self.deeper()) }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self.deeper())
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_seq(Run { of: self.deeper(), left: usize::from(!self.ends()) })
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_seq(Run { of: self.deeper(), left: len })
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(self, _: &'static str, len: usize, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_tuple(len, visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_map(Run { of: self.deeper(), left: usize::from(!self.ends()) })
    }

    fn deserialize_struct<V: Visitor<'de>>(self, _: &'static str, fields: &'static [&'static str], visitor: V) -> Result<V::Value, Error> {
        visitor.visit_seq(Run { of: self.deeper(), left: fields.len() })
    }

    fn deserialize_enum<V: Visitor<'de>>(self, name: &'static str, variants: &'static [&'static str], visitor: V) -> Result<V::Value, Error> {
        let at = self.picks.get(name).copied().unwrap_or(0);
        visitor.visit_enum(Pick { of: self.deeper(), name: variants[at] })
    }

    serde::forward_to_deserialize_any! { identifier ignored_any }
}

struct Names<'n>(&'n std::cell::Cell<&'static [&'static str]>);

impl<'de> Deserializer<'de> for Names<'_> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
        Err(serde::de::Error::custom("only an enum's names are read"))
    }

    fn deserialize_enum<V: Visitor<'de>>(self, _: &'static str, variants: &'static [&'static str], visitor: V) -> Result<V::Value, Error> {
        self.0.set(variants);
        self.deserialize_any(visitor)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string bytes byte_buf option unit
        unit_struct newtype_struct seq tuple tuple_struct map struct identifier ignored_any
    }
}
