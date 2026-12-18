//! The two tool signatures. Decode into Core types before borrowing the pool.
//! Copy only page metadata. A byte read takes a lease and encodes it later.

use halo_core::{
    Bytes, Evidence, Horizon, Id, Kind, Moment, Pool, Record, Relation, Select, Value as Scalar,
};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema, schema_for};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use serde_json::{Value, json};
use std::{
    fmt::{Display, Write},
    str::FromStr,
};

fn parse<'de, D: Deserializer<'de>, T: FromStr>(d: D) -> Result<T, D::Error>
where
    T::Err: Display,
{
    <&str>::deserialize(d)?.parse().map_err(D::Error::custom)
}

fn print<S: Serializer, T: Display>(value: &T, s: S) -> Result<S::Ok, S::Error> {
    s.collect_str(value)
}

// An omitted bookmark means live. A malformed bookmark must never mean live.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Clone, Copy, Serialize, Deserialize, JsonSchema)]
struct Key(
    #[serde(deserialize_with = "parse", serialize_with = "print")]
    #[schemars(with = "String", regex(pattern = "^[0-9a-fA-F]{16}#[1-9][0-9]{0,9}$"))]
    Id,
);

#[derive(Clone, Copy, Serialize, Deserialize, JsonSchema)]
struct At(
    #[serde(deserialize_with = "parse", serialize_with = "print")]
    #[schemars(
        with = "String",
        regex(pattern = "^[0-9a-fA-F]{16}@(0|[1-9][0-9]{0,9})$")
    )]
    Moment,
);

fn kinds(_: &mut SchemaGenerator) -> Schema {
    json_schema!({"type":"string", "enum":Kind::ALL.iter().map(|k| k.as_str()).collect::<Vec<_>>()})
}

fn relations(_: &mut SchemaGenerator) -> Schema {
    json_schema!({"type":"string", "enum":Relation::ALL.iter().map(|r| r.as_str()).collect::<Vec<_>>()})
}

fn evidence(_: &mut SchemaGenerator) -> Schema {
    json_schema!({"type":"string", "enum":Evidence::ALL.iter().map(|e| e.as_str()).collect::<Vec<_>>()})
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
enum Pick {
    State,
    Timeline,
    Since(At),
    History(String),
    Kind(
        #[serde(deserialize_with = "parse")]
        #[schemars(schema_with = "kinds")]
        Kind,
    ),
    Relation(
        #[serde(deserialize_with = "parse")]
        #[schemars(schema_with = "relations")]
        Relation,
    ),
    From(Key),
    To(Key),
    Scope(Key),
}

impl Pick {
    fn select(&self) -> Select<'_> {
        match self {
            Self::State => Select::State,
            Self::Timeline => Select::Timeline,
            Self::Since(t) => Select::Since(t.0),
            Self::History(path) => Select::History(path),
            Self::Kind(k) => Select::Kind(*k),
            Self::Relation(r) => Select::Relation(*r),
            Self::From(id) => Select::From(id.0),
            Self::To(id) => Select::To(id.0),
            Self::Scope(id) => Select::Scope(id.0),
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("dependentRequired" = {"before":["at"]}))]
pub(super) struct Query {
    select: Pick,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "At")]
    at: Option<At>,
    /// Continue with the previous page's at and next.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Key")]
    before: Option<Key>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "u8", range(min = 1, max = 64))]
    limit: Option<u8>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("oneOf" = [{"required":["id"]},{"required":["path"]}]))]
pub(super) struct Read {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Key")]
    id: Option<Key>,
    /// Exact indexed project path. Never opens a file on disk.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "String")]
    path: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "At")]
    at: Option<At>,
    /// Byte offset relative to this record.
    #[serde(default)]
    offset: u32,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "u16", range(min = 1, max = 4096))]
    limit: Option<u16>,
}

#[derive(Serialize, JsonSchema)]
struct Link {
    from: Key,
    #[schemars(schema_with = "relations")]
    relation: &'static str,
    to: Key,
    scope: Option<Key>,
}

#[derive(Serialize, JsonSchema)]
struct Location {
    space: Key,
    address: String,
}

#[derive(Serialize, JsonSchema)]
struct Sample {
    series: Key,
    /// Decimal text preserves 64-bit integers even for JavaScript readers.
    value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    f64_bits: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct Row {
    id: Key,
    through: At,
    #[schemars(schema_with = "kinds")]
    kind: &'static str,
    name: String,
    #[serde(rename = "type")]
    ty: String,
    #[schemars(schema_with = "evidence")]
    evidence: &'static str,
    nanos: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    link: Option<Link>,
    #[serde(skip_serializing_if = "Option::is_none")]
    location: Option<Location>,
    #[serde(skip_serializing_if = "Option::is_none")]
    length: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sample: Option<Sample>,
}

fn row(view: Horizon<'_>, r: Record<'_>) -> halo_core::Result<Row> {
    Ok(Row {
        id: Key(r.id),
        through: At(Moment::through(r.id)),
        kind: r.kind.as_str(),
        name: r.name.into(),
        ty: r.ty.into(),
        evidence: r.evidence.as_str(),
        nanos: r.nanos.to_string(),
        link: r.link.map(|l| Link {
            from: Key(l.from),
            to: Key(l.to),
            relation: l.relation.as_str(),
            scope: l.scope.map(Key),
        }),
        location: view.location(r.id)?.map(|(space, addr)| Location {
            space: Key(space),
            address: format!("0x{addr:x}"),
        }),
        length: r.range.map(|span| span.len),
        sample: r.sample.map(|(series, value)| {
            let (value, f64_bits) = match value {
                Scalar::U64(x) => (x.to_string(), None),
                Scalar::I64(x) => (x.to_string(), None),
                Scalar::F64(x) => (x.to_string(), Some(format!("{:016x}", x.to_bits()))),
            };
            Sample {
                series: Key(series),
                value,
                f64_bits,
            }
        }),
    })
}

#[derive(Serialize, JsonSchema)]
pub(super) struct Page {
    at: At,
    records: Vec<Row>,
    next: Option<Key>,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Data {
    Text(String),
    Hex(String),
}

#[derive(Serialize, JsonSchema)]
pub(super) struct Reading {
    at: At,
    record: Row,
    offset: u32,
    #[schemars(with = "Option<Data>")]
    data: Option<Chunk>,
    next: Option<u32>,
}

// A lease crosses the read lock. Materialize only the requested slice, after unlocking.
struct Chunk(Bytes);

impl Serialize for Chunk {
    fn serialize<S: Serializer>(&self, out: S) -> Result<S::Ok, S::Error> {
        match String::from_utf8(self.0.to_vec()) {
            Ok(text) => Data::Text(text),
            Err(e) => {
                let mut hex = String::with_capacity(e.as_bytes().len() * 2);
                for byte in e.as_bytes() {
                    write!(hex, "{byte:02x}").unwrap();
                }
                Data::Hex(hex)
            }
        }
        .serialize(out)
    }
}

type ResultOf<T> = Result<T, Box<dyn std::error::Error>>;

fn view(pool: &Pool, at: Option<At>) -> halo_core::Result<Horizon<'_>> {
    pool.at(at.map_or_else(|| pool.moment(), |t| t.0))
}

pub(super) trait Tool: serde::de::DeserializeOwned + JsonSchema {
    type Output: Serialize + JsonSchema;
    fn execute(self, pool: &Pool) -> ResultOf<Self::Output>;
}

impl Tool for Query {
    type Output = Page;
    fn execute(self, pool: &Pool) -> ResultOf<Page> {
        let n = self.limit.unwrap_or(32);
        if !(1..=64).contains(&n) {
            return Err("limit must be 1..64".into());
        }
        if self.before.is_some() && self.at.is_none() {
            return Err("continue with at and before".into());
        }
        let v = view(pool, self.at)?;
        let mut rows = v.query_before(self.select.select(), self.before.map(|id| id.0))?;
        let records = rows
            .by_ref()
            .take(n.into())
            .map(|r| row(v, r))
            .collect::<Result<Vec<_>, _>>()?;
        let next = rows.next().and_then(|_| records.last().map(|r| r.id));
        Ok(Page {
            at: At(v.moment()),
            records,
            next,
        })
    }
}

impl Tool for Read {
    type Output = Reading;
    fn execute(self, pool: &Pool) -> ResultOf<Reading> {
        let n = self.limit.unwrap_or(4096);
        if !(1..=4096).contains(&n) {
            return Err("limit must be 1..4096".into());
        }
        let v = view(pool, self.at)?;
        let record = match (self.id, self.path.as_deref()) {
            (Some(id), None) => v.read(id.0)?,
            (None, Some(path)) => v
                .head(path)
                .ok_or("no observation for this path at this moment")?,
            _ => return Err("choose exactly one id or path".into()),
        };
        let length = record.range.map_or(0, |s| s.len);
        if self.offset > length {
            return Err("offset outside the captured bytes".into());
        }
        let end = self.offset.saturating_add(n.into()).min(length);
        let bytes = v
            .bytes(record.id)?
            .and_then(|b| b.slice(self.offset as usize..end as usize));

        Ok(Reading {
            at: At(v.moment()),
            record: row(v, record)?,
            offset: self.offset,
            data: bytes.map(Chunk),
            next: (end < length).then_some(end),
        })
    }
}

fn describe<T: Tool>(name: &str, description: &str) -> Value {
    json!({
        "name": name, "description": description,
        "inputSchema": schema_for!(T), "outputSchema": schema_for!(T::Output),
        "annotations": {"readOnlyHint":true, "openWorldHint":false}
    })
}

pub(super) fn list() -> Value {
    let query = describe::<Query>(
        "halo_query",
        "Query one Core moment, newest first. State lists path heads, history lists one path, and from/to return recorded links. Continue with the same at and next as before.",
    );
    let read = describe::<Read>(
        "halo_read",
        "Read an observed ID or exact project path. Use at to hold a moment. Data is text, hex or null when no bytes were captured. Continue with the record ID and next as offset.",
    );
    json!({"tools":[query, read]})
}
