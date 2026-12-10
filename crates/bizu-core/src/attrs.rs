use serde::de::{
    self, DeserializeSeed, Deserializer, MapAccess, Visitor, value::BorrowedStrDeserializer,
};
use std::fmt;

/// The `key=value` attributes of a fence info string, as written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attrs {
    entries: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AttrError {
    /// A word that is not `key=value`, such as a bare flag or an unterminated quote.
    #[error("invalid attribute {0}")]
    Malformed(String),
    #[error("repeated attribute {0}")]
    Repeated(String),
    #[error("unknown attribute {0}")]
    Unknown(String),
    #[error("invalid attribute {key}={value}")]
    InvalidValue { key: String, value: String },
    #[error("{0}")]
    Custom(String),
}

impl de::Error for AttrError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self::Custom(msg.to_string())
    }

    fn unknown_field(field: &str, _expected: &'static [&'static str]) -> Self {
        Self::Unknown(field.to_owned())
    }
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl Attrs {
    /// Read `key=value key="quoted value"` words. Inside quotes, `\"` and `\\` are escapes.
    pub(crate) fn parse(text: &str) -> Result<Self, AttrError> {
        let mut entries: Vec<(String, String)> = vec![];
        let mut rest = text.trim_start();
        while !rest.is_empty() {
            let word_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let malformed = || AttrError::Malformed(rest[..word_end].to_owned());
            let (key, tail) = rest.split_once('=').ok_or_else(malformed)?;
            if !valid_key(key) {
                return Err(malformed());
            }
            // Quoted and bare values are the two cases; `if let` would bury the bare arm.
            #[allow(clippy::single_match_else)]
            let (value, after) = match tail.strip_prefix('"') {
                Some(quoted) => {
                    let mut value = String::new();
                    let mut chars = quoted.char_indices();
                    let end = loop {
                        match chars.next() {
                            Some((i, '"')) => break i + 1,
                            Some((_, '\\')) => match chars.next() {
                                Some((_, c @ ('"' | '\\'))) => value.push(c),
                                _ => return Err(malformed()),
                            },
                            Some((_, c)) => value.push(c),
                            None => return Err(malformed()),
                        }
                    };
                    let after = &quoted[end..];
                    if after.starts_with(|c: char| !c.is_whitespace()) {
                        return Err(malformed());
                    }
                    (value, after)
                }
                None => {
                    let end = tail.find(char::is_whitespace).unwrap_or(tail.len());
                    (tail[..end].to_owned(), &tail[end..])
                }
            };
            if entries.iter().any(|(k, _)| k == key) {
                return Err(AttrError::Repeated(key.to_owned()));
            }
            entries.push((key.to_owned(), value));
            rest = after.trim_start();
        }
        Ok(Self { entries })
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Entries in the order they were written.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Deserialize into a caller's type. Each value is read as the type of its target field
    /// asks, so `version=1.10` stays `"1.10"` for a `String` and `skip=yes` fails for a `bool`.
    pub fn deserialize<'de, T: de::Deserialize<'de>>(&'de self) -> Result<T, AttrError> {
        T::deserialize(AttrsDeserializer { attrs: self })
    }
}

struct AttrsDeserializer<'de> {
    attrs: &'de Attrs,
}

impl<'de> Deserializer<'de> for AttrsDeserializer<'de> {
    type Error = AttrError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, AttrError> {
        visitor.visit_map(Entries {
            entries: self.attrs.entries.iter(),
            value: None,
        })
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf
        option unit unit_struct newtype_struct seq tuple tuple_struct map struct enum
        identifier ignored_any
    }
}

struct Entries<'de> {
    entries: std::slice::Iter<'de, (String, String)>,
    value: Option<&'de (String, String)>,
}

impl<'de> MapAccess<'de> for Entries<'de> {
    type Error = AttrError;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, AttrError> {
        let Some(entry) = self.entries.next() else {
            return Ok(None);
        };
        self.value = Some(entry);
        seed.deserialize(BorrowedStrDeserializer::new(&entry.0))
            .map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, AttrError> {
        let (key, value) = self
            .value
            .take()
            .expect("serde reads a value only after its key");
        seed.deserialize(Value { key, value })
    }
}

struct Value<'de> {
    key: &'de str,
    value: &'de str,
}

impl Value<'_> {
    fn invalid(&self) -> AttrError {
        AttrError::InvalidValue {
            key: self.key.to_owned(),
            value: self.value.to_owned(),
        }
    }
}

macro_rules! parsed {
    ($($method:ident => $visit:ident),* $(,)?) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, AttrError> {
            // A value the type parses but rejects, such as `0` for a `NonZeroU32`, is invalid too.
            visitor
                .$visit(self.value.parse().map_err(|_| self.invalid())?)
                .map_err(|_: AttrError| self.invalid())
        }
    )*};
}

impl<'de> Deserializer<'de> for Value<'de> {
    type Error = AttrError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, AttrError> {
        visitor.visit_borrowed_str(self.value)
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, AttrError> {
        match self.value {
            "true" => visitor.visit_bool(true),
            "false" => visitor.visit_bool(false),
            _ => Err(self.invalid()),
        }
    }

    parsed! {
        deserialize_i8 => visit_i8, deserialize_i16 => visit_i16, deserialize_i32 => visit_i32,
        deserialize_i64 => visit_i64, deserialize_i128 => visit_i128,
        deserialize_u8 => visit_u8, deserialize_u16 => visit_u16, deserialize_u32 => visit_u32,
        deserialize_u64 => visit_u64, deserialize_u128 => visit_u128,
        deserialize_f32 => visit_f32, deserialize_f64 => visit_f64, deserialize_char => visit_char,
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, AttrError> {
        visitor.visit_some(self)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, AttrError> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, AttrError> {
        BorrowedStrDeserializer::<AttrError>::new(self.value)
            .deserialize_enum(name, variants, visitor)
    }

    serde::forward_to_deserialize_any! {
        str string bytes byte_buf unit unit_struct seq tuple tuple_struct map struct
        identifier ignored_any
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(deny_unknown_fields)]
    struct Shell {
        #[serde(default)]
        skip: bool,
        timeout: Option<u64>,
        version: Option<String>,
    }

    #[test]
    fn values_are_read_as_their_field_asks() {
        let attrs = Attrs::parse(r#"skip=true  version=1.10 timeout="30""#).unwrap();
        assert_eq!(
            attrs.deserialize::<Shell>().unwrap(),
            Shell {
                skip: true,
                timeout: Some(30),
                version: Some("1.10".into())
            }
        );
        assert_eq!(
            Attrs::parse("").unwrap().deserialize::<Shell>().unwrap(),
            Shell {
                skip: false,
                timeout: None,
                version: None
            }
        );
    }

    #[test]
    fn quoted_values_keep_spaces_and_escapes() {
        let attrs = Attrs::parse(r#"title="a \"b\" c" x=1"#).unwrap();
        assert_eq!(
            attrs.iter().collect::<Vec<_>>(),
            [("title", r#"a "b" c"#), ("x", "1")]
        );
    }

    #[test]
    fn errors_name_the_offending_word() {
        for (text, expected) in [
            ("skip", AttrError::Malformed("skip".into())),
            ("a=1 ,b=2", AttrError::Malformed(",b=2".into())),
            ("a=\"open", AttrError::Malformed("a=\"open".into())),
            ("a=\"x\"y", AttrError::Malformed("a=\"x\"y".into())),
            ("a=1 a=2", AttrError::Repeated("a".into())),
        ] {
            assert_eq!(Attrs::parse(text).unwrap_err(), expected, "{text}");
        }
        for (text, expected) in [
            (
                "skip=yes",
                AttrError::InvalidValue {
                    key: "skip".into(),
                    value: "yes".into(),
                },
            ),
            ("foo=bar", AttrError::Unknown("foo".into())),
        ] {
            let attrs = Attrs::parse(text).unwrap();
            assert_eq!(attrs.deserialize::<Shell>().unwrap_err(), expected);
        }
    }
}
