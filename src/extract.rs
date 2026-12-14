use std::net::IpAddr;

use anyhow::{Context, Result, anyhow};
use ipnet::IpNet;
use jaq_core::load::{Arena, File, Loader};
use jaq_core::{Compiler, Ctx, Vars, data, unwrap_valr};
use jaq_json::Val;
use serde::{Deserialize, Deserializer};

type Filter = jaq_core::Filter<data::JustLut<Val>>;

const MAX_SHOWN: usize = 200;

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub region: String,
    #[serde(deserialize_with = "prefix")]
    pub prefix: IpNet,
}

fn prefix<'de, D: Deserializer<'de>>(deserializer: D) -> Result<IpNet, D::Error> {
    let text = String::deserialize(deserializer)?;
    text.parse::<IpNet>()
        .or_else(|_| text.parse::<IpAddr>().map(IpNet::from))
        .map(|prefix| prefix.trunc())
        .map_err(|_| serde::de::Error::custom(format!("{text} is not a prefix")))
}

fn compile(code: &str) -> Result<Filter> {
    let defs = jaq_core::defs()
        .chain(jaq_std::defs())
        .chain(jaq_json::defs());
    let funs = jaq_core::funs()
        .chain(jaq_std::funs())
        .chain(jaq_json::funs());
    let arena = Arena::default();
    let modules = Loader::new(defs)
        .load(&arena, File { code, path: () })
        .map_err(|errors| {
            let errors: Vec<_> = errors.into_iter().map(|(_, error)| error).collect();
            anyhow!("extract is not a jq filter: {errors:?}")
        })?;
    Compiler::default()
        .with_funs(funs)
        .compile(modules)
        .map_err(|errors| {
            let errors: Vec<_> = errors.into_iter().flat_map(|(_, error)| error).collect();
            anyhow!("extract is not a jq filter: undefined {errors:?}")
        })
}

pub fn check(code: &str) -> Result<()> {
    compile(code).map(|_| ())
}

pub fn run(code: &str, input: &[u8]) -> Result<Vec<Record>> {
    let filter = compile(code)?;
    let input = jaq_json::read::parse_single(input)
        .map_err(|error| anyhow!("the source is not a JSON document: {error}"))?;
    let ctx = Ctx::<data::JustLut<Val>>::new(&filter.lut, Vars::new([]));
    filter
        .id
        .run((ctx, input))
        .map(unwrap_valr)
        .map(|value| {
            let text = value
                .map_err(|error| anyhow!("extract failed: {error}"))?
                .to_string();
            serde_json::from_str(&text).with_context(|| {
                let shown: String = text.chars().take(MAX_SHOWN).collect();
                format!("extract gave {shown}, not an object with a region and a prefix")
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(region: &str, prefix: &str) -> Record {
        Record {
            region: region.into(),
            prefix: prefix.parse().unwrap(),
        }
    }

    #[test]
    fn extracts_one_record_per_prefix() {
        let oracle = br#"{"regions": [
            {"region": "eu-frankfurt-1", "cidrs": [{"cidr": "130.61.0.0/16", "tags": ["OCI"]}, {"cidr": "138.1.0.0/20", "tags": ["OSN"]}]},
            {"region": "uk-london-1", "cidrs": [{"cidr": "132.145.0.0/17", "tags": ["OCI"]}]}
        ]}"#;
        assert_eq!(
            run(".regions[] | {region, prefix: .cidrs[].cidr}", oracle).unwrap(),
            [
                record("eu-frankfurt-1", "130.61.0.0/16"),
                record("eu-frankfurt-1", "138.1.0.0/20"),
                record("uk-london-1", "132.145.0.0/17"),
            ]
        );
    }

    #[test]
    fn filters_with_the_jq_standard_library() {
        let azure = br#"{"values": [
            {"name": "AzureCloud.westeurope", "properties": {"region": "westeurope", "addressPrefixes": ["13.69.0.0/17", "2603:1020:200::/46"]}},
            {"name": "Storage.westeurope", "properties": {"region": "westeurope", "addressPrefixes": ["13.69.40.64/26"]}},
            {"name": "AzureCloud", "properties": {"region": "", "addressPrefixes": ["13.64.0.0/11"]}}
        ]}"#;
        let filter = r#".values[] | select(.name | startswith("AzureCloud.")) | .properties | {region, prefix: .addressPrefixes[]}"#;
        assert_eq!(
            run(filter, azure).unwrap(),
            [
                record("westeurope", "13.69.0.0/17"),
                record("westeurope", "2603:1020:200::/46"),
            ]
        );
        let tested = r#".values[] | select(.name | test("^AzureCloud\\.")) | .properties | {region, prefix: .addressPrefixes[]}"#;
        assert_eq!(run(tested, azure).unwrap().len(), 2);
    }

    #[test]
    fn reports_what_went_wrong() {
        let error = |code: &str, input: &[u8]| format!("{:#}", run(code, input).unwrap_err());
        assert!(error(".[", b"{}").contains("extract is not a jq filter"));
        assert!(error("nothing_like_this", b"{}").contains("undefined"));
        assert!(error(".", b"<html>").contains("the source is not a JSON document"));
        assert!(error(".a.b", br#"{"a": 1}"#).contains("extract failed"));
        assert!(
            error(".", br#"{"region": "x", "prefixes": []}"#)
                .contains("not an object with a region and a prefix")
        );
        assert!(
            error(".", br#"{"region": "x", "prefix": "10.0.0.0/33"}"#)
                .contains("10.0.0.0/33 is not a prefix")
        );
        check(".regions[] | {region, prefix: .cidrs[].cidr}").unwrap();
    }

    #[test]
    fn reads_addresses_and_drops_host_bits() {
        let input = br#"[{"region": "a", "prefix": "192.0.2.7"}, {"region": "a", "prefix": "2001:db8::1/32"}]"#;
        assert_eq!(
            run(".[]", input).unwrap(),
            [record("a", "192.0.2.7/32"), record("a", "2001:db8::/32")]
        );
    }
}
