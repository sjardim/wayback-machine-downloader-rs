# Wayback Machine Downloader (Rust)

Download an entire website from the Internet Archive Wayback Machine.

This is a Rust port of the [wayback_machine_downloader](https://github.com/hartator/wayback-machine-downloader) Ruby gem. It keeps every flag of the original and adds retries, rate limiting, a progress bar and atomic writes.

## Installation

### 1. Install Rust

You need Rust 1.88 or newer. The easiest way to get it is [rustup](https://rustup.rs):

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Then make `cargo` available in your shell. If the installer did not edit your profile, add this line to `~/.zshrc` (or `~/.bashrc`) and open a new terminal:

```bash
. "$HOME/.cargo/env"
```

Check the version:

```bash
cargo --version
```

### 2. Compile

From the repository root:

```bash
cargo build --release
```

The binary is written to `target/release/wayback_machine_downloader`. You can run it from there:

```bash
./target/release/wayback_machine_downloader http://example.com
```

### 3. Install the command (optional)

To call `wayback_machine_downloader` from any folder, install it into `~/.cargo/bin`:

```bash
cargo install --path .
```

Run the same command again after pulling new changes to update it. To remove it, run `cargo uninstall wayback-machine-downloader`.

You can also skip installing and run straight from the source tree. Everything after `--` is passed to the tool:

```bash
cargo run --release -- http://example.com --list
```

## Basic usage

```bash
wayback_machine_downloader http://example.com
```

Files are saved in `./websites/example.com/`, keeping the original URL structure. For each file, the most recent capture is downloaded.

## How it works

The tool asks the Wayback Machine CDX API for every capture of the site, keeps the latest capture of each file (or all of them with `--all-timestamps`), and downloads the raw archived bytes (`id_` mode, so no Wayback toolbar or rewritten links).

## Options

| Flag | Description |
|---|---|
| `-d, --directory PATH` | Directory to save files into. Default is `./websites/` plus the domain name |
| `-s, --all-timestamps` | Download every capture, each in a folder named after its timestamp |
| `-f, --from TIMESTAMP` | Only captures on or after this timestamp (for example `20060716231334`) |
| `-t, --to TIMESTAMP` | Only captures on or before this timestamp |
| `-e, --exact-url` | Download only the given URL, not the whole site |
| `-o, --only FILTER` | Only download URLs matching this filter |
| `-x, --exclude FILTER` | Skip URLs matching this filter |
| `-a, --all` | Also save error pages (40x, 50x) and redirects (30x) |
| `-c, --concurrency N` | Files downloaded at the same time. Default is 1 |
| `-p, --maximum-snapshot N` | Maximum CDX index pages to read. Default is 100 |
| `-l, --list` | Print the file list as JSON instead of downloading |
| `--retries N` | Retries for network errors, interrupted downloads, 429 and 5xx responses. Default is 3 |
| `--timeout SECONDS` | Time allowed to connect, and between two pieces of received data. Default is 30 |
| `--rate-limit N` | Send at most N requests per second |
| `-q, --quiet` | Print only failures (on standard error) and the final summary |
| `--verbose` | Print diagnostics such as ignored files and retries |
| `-v, --version` | Print the version |

### Filters

A filter is a case insensitive substring by default:

```bash
wayback_machine_downloader http://example.com --only images/
```

Wrap it in slashes to use a regular expression. The flags `i` (ignore case), `m` (dot matches newline) and `x` (extended) are supported:

```bash
wayback_machine_downloader http://example.com --exclude "/\.(gif|jpe?g|png)$/i"
```

Regular expressions use the Rust [`regex`](https://docs.rs/regex) syntax, which has no lookaround or backreferences.

### Listing files

```bash
wayback_machine_downloader http://example.com --list > files.json
```

The JSON goes to standard output and progress messages go to standard error, so the output can be piped safely.

## Differences from the Ruby gem

* Failed requests (network errors, interrupted downloads, 429, 5xx) are retried with exponential backoff instead of crashing. A `Retry-After` header is honored. With `--all`, archived 5xx responses are saved without retrying, since retrying cannot change them.
* Large files no longer hit a total timeout: `--timeout` limits connecting and each wait for data.
* Each download streams into a hidden temporary file that is renamed when complete, so an interrupted run never leaves a truncated file. Running the same command again resumes where it stopped.
* When several URLs map to the same local file (for example `/` and `/index.html`), only the newest capture is downloaded.
* Archived paths containing `.` or `..` segments are refused, so a capture cannot write outside the backup directory.
* On Windows, device names such as `NUL` get a `_` suffix and trailing dots or spaces are escaped, so no two URLs share a file name.
* An unreadable first CDX index page is an error instead of "no files". A failing later page stops paging with a warning and keeps what was found.
* Valid 4 byte UTF8 characters above U+40000 in URLs are kept. The Ruby byte repair mangled them.
* Messages about ignored files are shown only with `--verbose`. Failed files are always reported on standard error.
* As in the Ruby gem, the exit code is 0 even when some files failed, because archives almost always miss a few captures. Fatal errors (unreachable index, invalid filter) exit with 1.
* `--list` keeps the Ruby output format (`file_url`, `timestamp`, `file_id`).

## Development

```bash
cargo test                          # unit, integration, CLI and property tests
cargo test --test live -- --ignored # tests against the real Wayback Machine
cargo clippy --all-targets -- -D warnings
cargo llvm-cov --fail-under-lines 80
```

Integration tests run against a local fake archive built with [wiremock](https://docs.rs/wiremock), so they need no network access.

## Credits

This project is based on [wayback-machine-downloader](https://github.com/hartator/wayback-machine-downloader) by Julian Khaleghy ([@hartator](https://github.com/hartator)) and its contributors. The command line interface, the file layout on disk, the filter syntax and the `--list` output all follow the original Ruby gem, so existing scripts and habits carry over. Many thanks to everyone who built and maintained it.

## License

MIT, like the original. The original Ruby gem is copyright Julian Khaleghy and contributors. See [LICENSE](LICENSE).
