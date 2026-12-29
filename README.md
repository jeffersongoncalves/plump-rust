![plump-rust](banners/plump-rust.png)

# plump-rust

Query [Plumb](https://plumbphp.dev) from the terminal: mechanically-scored Security, Maintenance and Ecosystem Health for PHP/Composer packages. Show a package's scores, trigger a fresh scan, or browse scan history. One native `plump` binary, no API key required.

```console
> plump show laravel/framework
  Package .................................................. laravel/framework
  Description ......................................... The Laravel Framework.
  Repository ............................ https://github.com/laravel/framework
  Abandoned ............................................................... no
  Last scanned ..................................... 2026-12-08T16:30:37+00:00

  Scanned at ....................................... 2026-12-08T15:39:20+00:00
  Reference ......................................................... v13.46.0
  Composite score ........................................................ 100
  Security score ......................................................... 100
  Maintenance score ...................................................... 100
  Ecosystem score ........................................................ 100
```

It replaces [plump-cli](https://github.com/jeffersongoncalves/plump-cli), the PHP version: same command, no runtime to install, starts in milliseconds.

## Install

**Scoop**

```console
scoop bucket add plump-rust https://github.com/jeffersongoncalves/plump-rust
scoop install plump-rust
```

**winget**

```console
winget install JeffersonGoncalves.PlumpRust
```

**Cargo**

```console
cargo install jeffersongoncalves-plump-rust
```

**Download**: grab the archive for your machine from [Releases](https://github.com/jeffersongoncalves/plump-rust/releases) (`x86_64-pc-windows-msvc` for most PCs, `aarch64-pc-windows-msvc` for ARM) and put `plump.exe` in a folder on your `PATH`. Linux (static musl) and macOS builds are there too.

Coming from plump-cli? Run `composer global remove jeffersongoncalves/plump-cli` first so the two `plump` commands don't clash.

## Commands

### `show`: package scores and latest scan

```console
plump show laravel/framework
```

### `scan`: trigger a scan

```console
plump scan laravel/framework
```

Queues an asynchronous scan (`202`) or returns the already-fresh cached result (`200`). Heavily rate limited server-side, see below.

### `history`: scan history

```console
plump history laravel/framework
plump history laravel/framework --sort=-scanned_at --limit=50
```

| Option | Default | |
|--------|---------|--|
| `--sort` | `-scanned_at` | sort order for the scan list |
| `--limit` | `20` | page size, clamped to 1..100 |

### `self-update`: update the binary

```console
plump self-update           # download the latest release and replace plump
plump self-update --check   # only check
```

If you installed with Scoop, winget or Cargo, update through them instead so they keep track of the version.

## Rate limits

Plumb's public API enforces these limits per IP; `plump` shows `429`/`503` responses (including `Retry-After`) as a readable error instead of a raw HTTP failure:

| Endpoint | Limit |
|----------|-------|
| GET (`show`, `history`) | 120 requests/minute |
| POST (`scan`) | 3 requests/15 minutes |

## Exit codes

| Code | |
|------|--|
| 0 | success (including "no scan yet" / "no history" warnings) |
| 1 | invalid package name, API or network error, or a usage error |

Colours are on in a terminal; `NO_COLOR=1` turns them off.

## Development

```console
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release      # target/release/plump(.exe)
```

Releases: bump `version` in `Cargo.toml`, commit, then push a tag with the same version (`git tag 0.2.0 && git push origin 0.2.0`). The workflow builds every target, publishes the release with all archives, and updates the Scoop manifest.

## License

MIT. See [LICENSE.md](LICENSE.md).
