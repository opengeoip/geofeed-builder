use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use model::Country;
use regex::Regex;
use serde::Deserialize;

use crate::extract;

const MAX_CITY: usize = 100;
const PACKAGED: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/operators.rs"));

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    #[serde(skip)]
    pub name: String,
    pub asn: Vec<u32>,
    pub extract: String,
    pub source: Source,
    #[serde(default)]
    pub skip: Vec<String>,
    pub regions: BTreeMap<String, Place>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub url: String,
    pub link: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub country: String,
    pub region: Option<String>,
    pub city: Option<String>,
}

pub fn is_trusted_url(url: &str) -> bool {
    let loopback = url
        .strip_prefix("http://")
        .and_then(|rest| rest.split(['/', ':']).next())
        .is_some_and(|host| host == "127.0.0.1" || host == "localhost");
    url.starts_with("https://") || loopback
}

fn name(path: &Path) -> Result<String> {
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    ensure!(
        !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
        "the file name must be made of lowercase letters, digits and hyphens"
    );
    Ok(name.to_string())
}

pub fn parse(name: &str, text: &str) -> Result<Definition> {
    let mut definition: Definition = toml::from_str(text)?;
    definition.name = name.to_string();
    definition.validate()?;
    Ok(definition)
}

fn load(path: &Path) -> Result<Definition> {
    let name = name(path)?;
    let text = fs::read_to_string(path)?;
    parse(&name, &text)
}

fn list(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "toml")
        {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

pub fn all(dir: Option<&Path>) -> Result<Vec<(String, Result<Definition>)>> {
    let Some(dir) = dir else {
        return Ok(PACKAGED
            .iter()
            .map(|(name, text)| (name.to_string(), parse(name, text)))
            .collect());
    };
    Ok(list(dir)?
        .into_iter()
        .map(|path| {
            let name = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            (name, load(&path))
        })
        .collect())
}

impl Definition {
    fn validate(&self) -> Result<()> {
        ensure!(!self.asn.is_empty(), "asn is empty");
        ensure!(
            self.asn.iter().collect::<BTreeSet<_>>().len() == self.asn.len(),
            "asn lists an AS twice"
        );
        ensure!(
            is_trusted_url(&self.source.url),
            "source.url is not an https URL"
        );
        if let Some(link) = &self.source.link {
            Regex::new(link).context("source.link is not a regular expression")?;
        }
        extract::check(&self.extract)?;
        ensure!(!self.regions.is_empty(), "regions is empty");
        for (id, place) in &self.regions {
            place.validate().with_context(|| format!("region {id}"))?;
        }
        for id in &self.skip {
            ensure!(
                !self.regions.contains_key(id),
                "region {id} is in both regions and skip"
            );
        }
        Ok(())
    }
}

impl Place {
    fn validate(&self) -> Result<()> {
        ensure!(
            Country::parse(&self.country).is_some_and(|country| country.as_str() == self.country),
            "{} is not an ISO 3166-1 alpha-2 code",
            self.country
        );
        if let Some(region) = &self.region {
            let code = region
                .strip_prefix(self.country.as_str())
                .and_then(|rest| rest.strip_prefix('-'))
                .unwrap_or_default();
            ensure!(
                (1..=3).contains(&code.len())
                    && code
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()),
                "{region} is not an ISO 3166-2 code of {}",
                self.country
            );
        }
        if let Some(city) = &self.city {
            ensure!(
                !city.is_empty()
                    && city.trim() == city
                    && city.chars().count() <= MAX_CITY
                    && !city
                        .chars()
                        .any(|c| c.is_control() || matches!(c, ',' | '"' | '#' | '<' | '>')),
                "city {city:?} cannot be written in a geofeed"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORACLE: &str = r#"
asn = [31898]
extract = '.regions[] | {region, prefix: .cidrs[].cidr}'
skip = ["us-gov-1"]

[source]
url = "https://docs.example/public_ip_ranges.json"

[regions]
eu-frankfurt-1 = { country = "DE", region = "DE-HE", city = "Frankfurt am Main" }
uk-london-1 = { country = "GB" }
"#;

    fn error(text: &str) -> String {
        format!("{:#}", parse("oracle", text).unwrap_err())
    }

    #[test]
    fn reads_a_definition() {
        let definition = parse("oracle", ORACLE).unwrap();
        assert_eq!(definition.name, "oracle");
        assert_eq!(definition.asn, [31898]);
        assert_eq!(definition.skip, ["us-gov-1"]);
        assert_eq!(definition.source.link, None);
        assert_eq!(
            definition.regions["eu-frankfurt-1"],
            Place {
                country: "DE".into(),
                region: Some("DE-HE".into()),
                city: Some("Frankfurt am Main".into()),
            }
        );
    }

    #[test]
    fn rejects_what_a_geofeed_cannot_carry() {
        for (from, to, expected) in [
            ("\"DE\"", "\"EU\"", "EU is not an ISO 3166-1 alpha-2 code"),
            ("\"GB\"", "\"UK\"", "UK is not an ISO 3166-1 alpha-2 code"),
            ("DE-HE", "FR-HE", "FR-HE is not an ISO 3166-2 code of DE"),
            (
                "DE-HE",
                "DE-HESSE",
                "DE-HESSE is not an ISO 3166-2 code of DE",
            ),
            ("Frankfurt am Main", "Frankfurt, Main", "cannot be written"),
            ("[31898]", "[]", "asn is empty"),
            ("[31898]", "[31898, 31898]", "asn lists an AS twice"),
            (
                "https://docs",
                "http://docs",
                "source.url is not an https URL",
            ),
            (
                "[\"us-gov-1\"]",
                "[\"uk-london-1\"]",
                "both regions and skip",
            ),
            (
                "{region, prefix",
                "{region prefix",
                "extract is not a jq filter",
            ),
            ("skip =", "skipped =", "unknown field"),
        ] {
            assert!(ORACLE.contains(from), "{from}");
            let message = error(&ORACLE.replace(from, to));
            assert!(message.contains(expected), "{message}");
        }
    }

    #[test]
    fn checks_the_link_pattern_and_the_file_name() {
        let linked = ORACLE.replace("[regions]", "link = '[a-z'\n\n[regions]");
        assert!(error(&linked).contains("source.link is not a regular expression"));
        assert!(load(Path::new("operators/Oracle Cloud.toml")).is_err());
        assert_eq!(
            name(Path::new("operators/oracle-cloud.toml")).unwrap(),
            "oracle-cloud"
        );
    }

    #[test]
    fn packages_valid_definitions() {
        let packaged = all(None).unwrap();
        assert!(!packaged.is_empty());
        for (operator, definition) in packaged {
            assert_eq!(
                name(Path::new(&format!("{operator}.toml"))).unwrap(),
                operator
            );
            let definition = definition.unwrap_or_else(|error| panic!("{operator}: {error:#}"));
            assert_eq!(definition.name, operator);
        }
    }

    #[test]
    fn trusts_https_and_loopback_only() {
        assert!(is_trusted_url("https://docs.example/ranges.json"));
        assert!(is_trusted_url("http://127.0.0.1:8080/ranges.json"));
        assert!(is_trusted_url("http://localhost/ranges.json"));
        assert!(!is_trusted_url("http://docs.example/ranges.json"));
        assert!(!is_trusted_url("http://127.0.0.1.example/ranges.json"));
        assert!(!is_trusted_url("ftp://docs.example/ranges.json"));
    }
}
