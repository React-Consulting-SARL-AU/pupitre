#![allow(
    clippy::large_enum_variant,
    clippy::enum_variant_names,
    clippy::option_option
)]

include!(concat!(env!("OUT_DIR"), "/schema.rs"));

/// A boolean the schema fixes: any other value is refused, so a union on it picks the right branch.
macro_rules! fixed_boolean {
    ($name:ident, $value:literal) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
        pub struct $name;

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_bool($value)
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                match <bool as serde::Deserialize>::deserialize(deserializer)? {
                    $value => Ok(Self),
                    other => Err(serde::de::Error::custom(format!(
                        "expected {}, found {other}",
                        $value
                    ))),
                }
            }
        }
    };
}

fixed_boolean!(True, true);
fixed_boolean!(False, false);

/// A key that is there, null or not: serde's `default` alone would read a null as absent.
fn present<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    <Option<T> as serde::Deserialize>::deserialize(deserializer).map(Some)
}
