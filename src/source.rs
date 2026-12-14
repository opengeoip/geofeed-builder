use std::collections::BTreeSet;
use std::fs;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use fetch::Fetcher;
use regex::Regex;

use crate::definition::{Definition, is_trusted_url};

pub struct Document {
    pub url: String,
    pub bytes: Vec<u8>,
}

fn download(fetcher: &Fetcher, name: String, url: &str, retries: &[Duration]) -> Result<Vec<u8>> {
    let source = fetch::Source::new(name, url);
    fetcher.fetch_with_retries(&source, retries, |error, delay| {
        eprintln!("{error:#}, trying again in {} s", delay.as_secs());
    })?;
    let path = source.path(fetcher.dir());
    fs::read(&path).with_context(|| format!("reading {}", path.display()))
}

pub fn link(pattern: &str, page: &str) -> Result<String> {
    let pattern = Regex::new(pattern)?;
    let links: BTreeSet<&str> = pattern
        .find_iter(page)
        .map(|found| found.as_str())
        .collect();
    let links: Vec<&str> = links.into_iter().collect();
    let [link] = links[..] else {
        bail!(
            "source.link matches {} links of the page, not a single one",
            links.len()
        );
    };
    ensure!(
        is_trusted_url(link),
        "source.link matches {link}, not an https URL"
    );
    Ok(link.to_string())
}

pub fn fetch(fetcher: &Fetcher, definition: &Definition, retries: &[Duration]) -> Result<Document> {
    let name = &definition.name;
    let url = match &definition.source.link {
        Some(pattern) => {
            let page = download(
                fetcher,
                format!("{name}.page"),
                &definition.source.url,
                retries,
            )?;
            link(pattern, &String::from_utf8_lossy(&page))?
        }
        None => definition.source.url.clone(),
    };
    let bytes = download(fetcher, format!("{name}.json"), &url, retries)?;
    Ok(Document { url, bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATTERN: &str = r#"https://download\.example/[^"]+/ServiceTags_Public_[0-9]+\.json"#;

    #[test]
    fn finds_the_link_of_the_page() {
        let page = r#"<a href="https://download.example/7/1/ServiceTags_Public_20261207.json">Download</a>
            <a href="https://download.example/7/1/ServiceTags_Public_20261207.json">click here</a>"#;
        assert_eq!(
            link(PATTERN, page).unwrap(),
            "https://download.example/7/1/ServiceTags_Public_20261207.json"
        );
    }

    #[test]
    fn refuses_a_page_without_a_single_link() {
        let error = |page: &str| format!("{:#}", link(PATTERN, page).unwrap_err());
        assert!(error("<p>moved</p>").contains("matches 0 links"));
        let two = r#""https://download.example/a/ServiceTags_Public_1.json" "https://download.example/a/ServiceTags_Public_2.json""#;
        assert!(error(two).contains("matches 2 links"));
        let plain = format!(
            "{:#}",
            link(
                r"http://[a-z.]+/ranges\.json",
                "http://download.example/ranges.json"
            )
            .unwrap_err()
        );
        assert!(plain.contains("not an https URL"));
    }
}
