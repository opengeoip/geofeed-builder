use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use fetch::Fetcher;

use crate::definition::{self, Definition};
use crate::feed::{self, Feed, MARKER};
use crate::{extract, source};

const TIMEOUT: Duration = Duration::from_secs(300);
const MAX_SIZE: u64 = 256 << 20;
const MAX_LISTED: usize = 20;
const MAX_LINE: usize = 1000;

pub struct Options {
    pub definitions: Option<PathBuf>,
    pub output_dir: PathBuf,
    pub data_dir: PathBuf,
    pub base_url: Option<String>,
    pub max_shrink: u8,
    pub report: Option<PathBuf>,
    pub retries: Vec<Duration>,
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn unknown(feed: &Feed) -> String {
    let mut regions: Vec<String> = feed
        .unknown
        .iter()
        .take(MAX_LISTED)
        .map(|(region, prefixes)| format!("{region} ({prefixes})"))
        .collect();
    if feed.unknown.len() > MAX_LISTED {
        regions.push(format!("and {} more", feed.unknown.len() - MAX_LISTED));
    }
    regions.join(", ")
}

fn line(text: &str) -> String {
    let mut line: String = text
        .chars()
        .map(|c| if c.is_control() || c == '`' { ' ' } else { c })
        .take(MAX_LINE)
        .collect();
    if text.chars().count() > MAX_LINE {
        line.push('…');
    }
    line
}

fn write(path: &Path, text: &str) -> Result<()> {
    let partial = path.with_extension("csv.part");
    fs::write(&partial, text).with_context(|| format!("writing {}", partial.display()))?;
    fs::rename(&partial, path).with_context(|| format!("writing {}", path.display()))
}

fn generate(fetcher: &Fetcher, definition: &Definition, options: &Options) -> Result<(Feed, bool)> {
    let document = source::fetch(fetcher, definition, &options.retries)?;
    let records = extract::run(&definition.extract, &document.bytes)?;
    let feed = feed::build(definition, &document.url, &records)?;
    ensure!(!records.is_empty(), "extract gave no prefix");
    ensure!(
        feed.entries > 0,
        "no prefix is in a region of the definition, the source has {}",
        unknown(&feed)
    );
    let path = options.output_dir.join(format!("{}.csv", definition.name));
    let published = fs::read(&path).ok();
    if let Some(published) = &published {
        let before = feed::entries(published)?;
        ensure!(
            feed.entries * 100 >= before * usize::from(100 - options.max_shrink.min(100)),
            "{} entries, over {} % fewer than the {before} of the published file",
            feed.entries,
            options.max_shrink
        );
    }
    let changed = published.as_deref() != Some(feed.text.as_bytes());
    if changed {
        write(&path, &feed.text)?;
    }
    Ok((feed, changed))
}

fn is_generated(path: &Path) -> bool {
    let mut start = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(MARKER.len() as u64).read_to_end(&mut start))
        .is_ok()
        && start == MARKER.as_bytes()
}

fn prune(dir: &Path, names: &BTreeSet<String>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.extension().is_some_and(|extension| extension == "csv")
            && !names.contains(&stem(&path))
            && is_generated(&path)
        {
            fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))?;
            eprintln!("{}: removed, it has no definition", stem(&path));
        }
    }
    Ok(())
}

pub fn run(options: &Options) -> Result<bool> {
    let definitions = definition::all(options.definitions.as_deref())?;
    fs::create_dir_all(&options.output_dir)
        .with_context(|| format!("creating {}", options.output_dir.display()))?;
    let fetcher = Fetcher::with_options(
        &options.data_dir,
        fetch::Options {
            global_timeout: Some(TIMEOUT),
            max_size: MAX_SIZE,
            ..fetch::Options::default()
        },
    )?;

    let mut complete = true;
    let mut report = String::new();
    let mut index = String::from("url,asn\n");
    let mut names = BTreeSet::new();
    for (name, definition) in definitions {
        names.insert(name.clone());
        let result = definition.and_then(|definition| {
            let generated = generate(&fetcher, &definition, options);
            if let Some(base) = &options.base_url
                && options.output_dir.join(format!("{name}.csv")).exists()
            {
                let asns: Vec<String> = definition.asn.iter().map(u32::to_string).collect();
                writeln!(
                    index,
                    "{}/{name}.csv,{}",
                    base.trim_end_matches('/'),
                    asns.join(" ")
                )?;
            }
            generated
        });
        let mut lines = Vec::new();
        match result {
            Ok((feed, changed)) => {
                eprintln!(
                    "{name}: {} entries in {} regions, {}",
                    feed.entries,
                    feed.regions,
                    if changed { "written" } else { "unchanged" }
                );
                if !feed.unknown.is_empty() {
                    lines.push(format!(
                        "{name}: prefixes left out, their regions are not in the definition: {}",
                        unknown(&feed)
                    ));
                }
                if feed.conflicts > 0 {
                    lines.push(format!(
                        "{name}: {} prefixes left out, regions in different places list them",
                        feed.conflicts
                    ));
                }
            }
            Err(error) => {
                complete = false;
                lines.push(format!("{name}: failed: {error:#}"));
            }
        }
        for text in lines {
            let text = line(&text);
            eprintln!("{text}");
            writeln!(report, "{text}")?;
        }
    }

    prune(&options.output_dir, &names)?;
    if options.base_url.is_some() {
        let path = options.output_dir.join("index.csv");
        fs::write(&path, index).with_context(|| format!("writing {}", path.display()))?;
    }
    if let Some(path) = &options.report {
        fs::write(path, report).with_context(|| format!("writing {}", path.display()))?;
    }
    Ok(complete)
}

pub fn check(definitions: Option<&Path>) -> Result<bool> {
    let mut valid = true;
    for (name, definition) in definition::all(definitions)? {
        match definition {
            Ok(definition) => eprintln!(
                "{name}: {} regions, AS {}",
                definition.regions.len(),
                definition
                    .asn
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(" ")
            ),
            Err(error) => {
                valid = false;
                eprintln!("{name}: {error:#}");
            }
        }
    }
    Ok(valid)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    use tempfile::TempDir;

    use super::*;

    type Routes = Arc<Mutex<BTreeMap<String, (u16, String)>>>;

    struct Server {
        url: String,
        routes: Routes,
    }

    impl Server {
        fn start() -> Server {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let routes = Routes::default();
            let served = Arc::clone(&routes);
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let mut stream = stream.unwrap();
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut request = String::new();
                    reader.read_line(&mut request).unwrap();
                    let mut header = String::new();
                    while reader.read_line(&mut header).unwrap() > 2 {
                        header.clear();
                    }
                    let path = request.split(' ').nth(1).unwrap_or_default();
                    let (status, body) = served
                        .lock()
                        .unwrap()
                        .get(path)
                        .cloned()
                        .unwrap_or((404, String::new()));
                    write!(
                        stream,
                        "HTTP/1.1 {status} Status\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .unwrap();
                }
            });
            Server { url, routes }
        }

        fn serve(&self, path: &str, status: u16, body: &str) {
            self.routes
                .lock()
                .unwrap()
                .insert(path.to_string(), (status, body.to_string()));
        }
    }

    struct Fixture {
        server: Server,
        dir: TempDir,
    }

    impl Fixture {
        fn new() -> Fixture {
            let fixture = Fixture {
                server: Server::start(),
                dir: TempDir::new().unwrap(),
            };
            fs::create_dir(fixture.dir.path().join("operators")).unwrap();
            fixture
        }

        fn define(&self, name: &str, source: &str, regions: &str) {
            let text = format!(
                "asn = [64500, 64501]\nextract = '.[] | {{region, prefix: .prefixes[]}}'\n\n\
                 [source]\n{source}\n\n[regions]\n{regions}\n"
            );
            fs::write(self.dir.path().join(format!("operators/{name}.toml")), text).unwrap();
        }

        fn define_direct(&self, name: &str) {
            self.define(
                name,
                &format!("url = \"{}/{name}.json\"", self.server.url),
                "frankfurt = { country = \"DE\", city = \"Frankfurt am Main\" }\nlondon = { country = \"GB\" }",
            );
        }

        fn options(&self) -> Options {
            Options {
                definitions: Some(self.dir.path().join("operators")),
                output_dir: self.dir.path().join("feeds"),
                data_dir: self.dir.path().join("data"),
                base_url: Some("https://feeds.example/geofeeds/".to_string()),
                max_shrink: 50,
                report: Some(self.dir.path().join("report.txt")),
                retries: Vec::new(),
            }
        }

        fn read(&self, path: &str) -> String {
            fs::read_to_string(self.dir.path().join(path)).unwrap()
        }

        fn lines(&self, path: &str) -> Vec<String> {
            self.read(path)
                .lines()
                .skip(1)
                .map(str::to_string)
                .collect()
        }
    }

    const RANGES: &str = r#"[
        {"region": "london", "prefixes": ["198.51.100.0/24", "2001:db8:1::/48"]},
        {"region": "frankfurt", "prefixes": ["192.0.2.0/24", "203.0.113.0/24"]}
    ]"#;

    #[test]
    fn writes_a_feed_per_operator_and_their_index() {
        let fixture = Fixture::new();
        fixture.define_direct("direct");
        fixture.server.serve("/direct.json", 200, RANGES);
        let link = format!("{}/files/ranges_20261207.json", fixture.server.url);
        fixture.define(
            "linked",
            &format!(
                "url = \"{}/download\"\nlink = '{}/files/ranges_[0-9]+\\.json'",
                fixture.server.url, fixture.server.url
            ),
            "london = { country = \"GB\", region = \"GB-ENG\", city = \"London\" }",
        );
        fixture.server.serve(
            "/download",
            200,
            &format!("<a href=\"{link}\">Download</a> <a href=\"{link}\">click here</a>"),
        );
        fixture.server.serve(
            "/files/ranges_20261207.json",
            200,
            r#"[{"region": "london", "prefixes": ["198.51.100.0/24"]}]"#,
        );

        for written in ["written", "unchanged"] {
            assert!(run(&fixture.options()).unwrap(), "{written}");
            assert_eq!(
                fixture.read("feeds/direct.csv"),
                format!(
                    "{MARKER} from {}/direct.json\n\
                     192.0.2.0/24,DE,,Frankfurt am Main,\n\
                     198.51.100.0/24,GB,,,\n\
                     203.0.113.0/24,DE,,Frankfurt am Main,\n\
                     2001:db8:1::/48,GB,,,\n",
                    fixture.server.url
                )
            );
            assert_eq!(
                fixture.read("feeds/linked.csv"),
                format!("{MARKER} from {link}\n198.51.100.0/24,GB,GB-ENG,London,\n")
            );
            assert_eq!(
                fixture.read("feeds/index.csv"),
                "url,asn\n\
                 https://feeds.example/geofeeds/direct.csv,64500 64501\n\
                 https://feeds.example/geofeeds/linked.csv,64500 64501\n"
            );
            assert_eq!(fixture.read("report.txt"), "");
        }
    }

    #[test]
    fn keeps_the_published_feed_of_an_operator_that_fails() {
        let fixture = Fixture::new();
        fixture.define_direct("down");
        fixture.define_direct("up");
        fixture.server.serve("/down.json", 200, RANGES);
        fixture.server.serve("/up.json", 200, RANGES);
        assert!(run(&fixture.options()).unwrap());
        let published = fixture.read("feeds/down.csv");

        for (status, body, expected) in [
            (503, "", "503"),
            (200, "<html>maintenance</html>", "not a JSON document"),
            (200, r#"{"regions": []}"#, "extract failed"),
            (200, "[]", "extract gave no prefix"),
            (
                200,
                r#"[{"region": "paris`\n@everyone", "prefixes": ["192.0.2.0/24"]}]"#,
                "no prefix is in a region of the definition, the source has paris  @everyone (1)",
            ),
        ] {
            fixture.server.serve("/down.json", status, body);
            fixture.server.serve(
                "/up.json",
                200,
                r#"[{"region": "london", "prefixes": ["198.51.100.0/24", "192.0.2.0/24"]}]"#,
            );
            assert!(!run(&fixture.options()).unwrap());
            assert_eq!(fixture.read("feeds/down.csv"), published);
            assert_eq!(fixture.lines("feeds/up.csv").len(), 2);
            assert_eq!(fixture.lines("feeds/index.csv").len(), 2);
            let report = fixture.read("report.txt");
            assert!(report.starts_with("down: failed: "), "{report}");
            assert!(report.contains(expected), "{report}");
            assert_eq!(report.lines().count(), 1);
        }
    }

    #[test]
    fn refuses_a_feed_that_shrinks_too_much() {
        let fixture = Fixture::new();
        fixture.define_direct("shrinking");
        fixture.server.serve("/shrinking.json", 200, RANGES);
        assert!(run(&fixture.options()).unwrap());

        fixture.server.serve(
            "/shrinking.json",
            200,
            r#"[{"region": "london", "prefixes": ["198.51.100.0/24"]}]"#,
        );
        assert!(!run(&fixture.options()).unwrap());
        assert_eq!(fixture.lines("feeds/shrinking.csv").len(), 4);
        assert!(
            fixture
                .read("report.txt")
                .contains("1 entries, over 50 % fewer than the 4 of the published file")
        );

        let options = Options {
            max_shrink: 75,
            ..fixture.options()
        };
        assert!(run(&options).unwrap());
        assert_eq!(fixture.lines("feeds/shrinking.csv").len(), 1);
    }

    #[test]
    fn reports_the_prefixes_it_leaves_out() {
        let fixture = Fixture::new();
        fixture.define_direct("growing");
        fixture.server.serve(
            "/growing.json",
            200,
            r#"[
                {"region": "london", "prefixes": ["198.51.100.0/24", "2001:db8:1::/48"]},
                {"region": "paris", "prefixes": ["192.0.2.0/24", "203.0.113.0/24"]},
                {"region": "frankfurt", "prefixes": ["198.51.100.0/24"]}
            ]"#,
        );
        let options = Options {
            base_url: None,
            ..fixture.options()
        };
        assert!(run(&options).unwrap());
        assert_eq!(
            fixture.lines("feeds/growing.csv"),
            ["2001:db8:1::/48,GB,,,"]
        );
        assert!(!fixture.dir.path().join("feeds/index.csv").exists());
        assert_eq!(
            fixture.read("report.txt"),
            "growing: prefixes left out, their regions are not in the definition: paris (2)\n\
             growing: 1 prefixes left out, regions in different places list them\n"
        );
    }

    #[test]
    fn removes_the_feed_of_a_removed_operator() {
        let fixture = Fixture::new();
        fixture.define_direct("kept");
        fixture.define_direct("removed");
        fixture.server.serve("/kept.json", 200, RANGES);
        fixture.server.serve("/removed.json", 200, RANGES);
        assert!(run(&fixture.options()).unwrap());
        fs::write(fixture.dir.path().join("feeds/manual.csv"), "url,asn\n").unwrap();
        fs::remove_file(fixture.dir.path().join("operators/removed.toml")).unwrap();
        fs::write(fixture.dir.path().join("operators/Broken.toml"), "asn = [").unwrap();
        fs::write(
            fixture.dir.path().join("feeds/Broken.csv"),
            format!("{MARKER} from an earlier run\n"),
        )
        .unwrap();

        assert!(!run(&fixture.options()).unwrap());
        let mut files: Vec<String> = fs::read_dir(fixture.dir.path().join("feeds"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        assert_eq!(files, ["Broken.csv", "index.csv", "kept.csv", "manual.csv"]);
        assert_eq!(
            fixture.lines("feeds/index.csv"),
            ["https://feeds.example/geofeeds/kept.csv,64500 64501"]
        );
        assert!(fixture.read("report.txt").starts_with("Broken: failed: "));
    }

    #[test]
    fn checks_definitions_without_the_network() {
        let fixture = Fixture::new();
        fixture.define_direct("valid");
        let operators = fixture.dir.path().join("operators");
        assert!(check(Some(&operators)).unwrap());
        fixture.define(
            "invalid",
            "url = \"http://ranges.example/\"",
            "london = { country = \"GB\" }",
        );
        assert!(!check(Some(&operators)).unwrap());
        assert!(check(Some(&fixture.dir.path().join("missing"))).is_err());
        assert!(check(None).unwrap());
    }
}
