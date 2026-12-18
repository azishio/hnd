//! Read an isolated HND v0.5 document. Only the concrete JSON subset of CUE
//! is supported. Never let CUE unify two revisions or silently merge keys.
use std::{
    fmt, fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

use anyhow::{Context, Result, ensure};
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// The bytes used to compute the digest are also the ones we parse.
#[derive(Clone)]
pub struct Document {
    bytes: Vec<u8>,
}

impl From<Vec<u8>> for Document {
    fn from(bytes: Vec<u8>) -> Self {
        Self { bytes }
    }
}

impl Document {
    pub fn read(path: &Path) -> Result<Self> {
        let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
        Ok(Self { bytes })
    }

    pub fn sha256(&self) -> String {
        format!("{:x}", Sha256::digest(&self.bytes))
    }

    pub fn json(&self) -> Result<Value> {
        strict_json(&self.bytes)
    }

    pub fn approved(&self, pin: &str) -> Result<Value> {
        ensure!(pin == self.sha256(), "baseline digest mismatch (SHA-256)");
        self.json()
    }

    pub fn topology(&self) -> Result<Value> {
        let text = std::str::from_utf8(&self.bytes)?;
        let (header, body) = text.split_once(':').context("expected topology:")?;
        let fields: Vec<_> = header.split_whitespace().collect();
        let hierarchical = match fields.as_slice() {
            ["package", "hierarchy", "topology"] => true,
            ["package", "lab", "topology"] => false,
            _ => anyhow::bail!("expected package hierarchy or lab followed by topology:"),
        };
        let value = strict_json(body.as_bytes()).context("expected a concrete JSON topology")?;
        ensure!(
            value.get("root").is_some() == hierarchical,
            "package and topology shape disagree"
        );
        let mut process = Command::new("cue")
            .args(["export", "-e", "topology", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("cannot start cue export (run mise install)")?;
        let written = process
            .stdin
            .take()
            .context("missing CUE stdin")?
            .write_all(&self.bytes);
        let output = process.wait_with_output()?;
        ensure!(
            output.status.success(),
            "cue export: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        written?;
        ensure!(
            serde_json::from_slice::<Value>(&output.stdout)? == value,
            "CUE export mismatch"
        );
        Ok(value)
    }
}

// serde_json::Value normally keeps only the last occurrence of a key. Enforce
// uniqueness recursively before dispatching to any typed document parser.
fn strict_json(bytes: &[u8]) -> Result<Value> {
    Ok(serde_json::from_slice::<Unique>(bytes)?.0)
}

struct Unique(Value);

impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        decoder.deserialize_any(UniqueVisitor).map(Self)
    }
}

struct UniqueVisitor;

impl<'de> Visitor<'de> for UniqueVisitor {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("JSON with unique object keys")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Value, M::Error> {
        let mut result = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if result.contains_key(&key) {
                return Err(de::Error::custom(format!("duplicate key {key:?}")));
            }
            result.insert(key, map.next_value::<Unique>()?.0);
        }
        Ok(Value::Object(result))
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Value, S::Error> {
        let mut items = Vec::new();
        while let Some(Unique(item)) = seq.next_element()? {
            items.push(item);
        }
        Ok(Value::Array(items))
    }

    fn visit_str<E>(self, s: &str) -> Result<Value, E> {
        Ok(s.into())
    }
    fn visit_u64<E>(self, n: u64) -> Result<Value, E> {
        Ok(n.into())
    }
    fn visit_i64<E>(self, n: i64) -> Result<Value, E> {
        Ok(n.into())
    }
    fn visit_bool<E>(self, b: bool) -> Result<Value, E> {
        Ok(b.into())
    }
    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    // The model validator accepts fractional thresholds, e.g. packet loss.
    fn visit_f64<E: de::Error>(self, n: f64) -> Result<Value, E> {
        serde_json::Number::from_f64(n)
            .map(Value::Number)
            .ok_or_else(|| E::custom("non-finite JSON number"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_key_inside_list_is_rejected() {
        let err = strict_json(br#"[{"x":null,"\u0078":false}]"#).unwrap_err();
        assert!(err.to_string().contains("duplicate key"));
    }

    #[test]
    fn never_evaluate_expressions_or_extra_fields() {
        for text in [
            r#"package lab
topology: {"version":"0.5", "networks": {}} & {}"#,
            r#"package lab
import "os"
topology: {}"#,
            r#"package lab
topology: {"root":{}}"#,
        ] {
            assert!(
                Document {
                    bytes: text.as_bytes().to_vec()
                }
                .topology()
                .is_err()
            );
        }
    }
}
