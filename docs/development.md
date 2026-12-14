# Development

## Building and checking

The toolchain comes from the distribution (`apt install cargo`). The minimum Rust version is 1.88.

```sh
cargo build --release
cargo test
cargo clippy --all-targets
cargo fmt --check
```

The tests need no network: they serve the range files from a local HTTP server. One of them reads every definition of `operators`.

The code has no comments: explanations live in these documents.

## Modules

| Module | Role |
|---|---|
| `main` | the `geofeed-builder` command and its arguments |
| `generate` | the `generate` and `check` commands, the index and the report |
| `definition` | reads and validates the definitions, built in or from a directory |
| `source` | downloads the range file, through the page that links to it when there is one |
| `extract` | runs the jq filter |
| `feed` | writes the geofeed and reads it back |

`build.rs` lists the files of `operators` so that they are built into the binary.

## Contributing

Every change goes through a pull request, merged by squash. The pull request title becomes the commit message and follows [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `docs:`…, `!` for a breaking change): versions and the changelog are derived from it.

The operator definitions are in `operators`. Adding one needs no code, see [Definitions](definitions.md). The workflow of [geofeeds](https://github.com/opengeoip/geofeeds) runs the latest release every day, so a definition reaches it once it is released.

## CI

On every pull request: formatting, Clippy with warnings as errors, tests, a check with Rust 1.88, a static musl build and the pull request title. When a pull request changes `operators`, a job also generates the geofeeds from the operators' files. `CI result` is the single required check.

## Releases

[release-plz](https://release-plz.dev/) keeps a release pull request open with the next version and `CHANGELOG.md`. Merging it tags `vX.Y.Z` and publishes the release, which builds static `x86_64` and `aarch64` Linux binaries with `SHA256SUMS` and build provenance.

release-plz acts as the `opengeoip-bot` GitHub App, so that its pull requests and releases trigger the other workflows. Its client ID is the `BOT_CLIENT_ID` organisation variable, its private key the `BOT_PRIVATE_KEY` secret of the `release` environment, usable from `main` only. A release can be rebuilt by hand from *Actions → Release*.

## Dependencies

The download cache, the geofeed parser and the country codes are the `fetch`, `src-geofeed` and `model` crates of [geoip-builder](https://github.com/opengeoip/geoip-builder), taken from its repository at a release tag. A geofeed is therefore checked by the parser that will read it.

[Renovate](https://docs.renovatebot.com/) opens grouped pull requests every Monday for Rust crates, that tag and GitHub Actions (pinned by SHA).
