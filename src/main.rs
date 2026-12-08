mod out;
mod plumb;

use clap::{CommandFactory, Parser, Subcommand};
use out::Out;
use plumb::{Client, text};
use serde_json::Value;
use std::process::ExitCode;

const REPO_OWNER: &str = "jeffersongoncalves";
const REPO_NAME: &str = "plump-rust";

/// Query PHP package quality scores from Plumb (plumbphp.dev).
#[derive(Parser)]
#[command(name = "plump", version)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Show a package's quality scores and latest scan from Plumb
    Show {
        /// Package name (vendor/name)
        package: String,
    },
    /// Trigger a Plumb scan for a package (rate limited: 3 requests/15 minutes)
    Scan {
        /// Package name (vendor/name)
        package: String,
    },
    /// List historical scans for a package on Plumb
    History {
        /// Package name (vendor/name)
        package: String,
        /// Sort order for the scan list
        #[arg(long, default_value = "-scanned_at")]
        sort: String,
        /// Page size (max 100)
        #[arg(long, default_value = "20")]
        limit: String,
    },
    /// Update the plump CLI to the latest version
    SelfUpdate {
        /// Only check for updates without installing
        #[arg(long)]
        check: bool,
    },
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            let _ = e.print();
            // Like Symfony Console: usage errors exit 1, help/version exit 0.
            return ExitCode::from(u8::from(e.use_stderr()));
        }
    };
    let out = Out::new();
    let ok = match cli.command {
        None => {
            let _ = Cli::command().print_help();
            true
        }
        Some(Command::Show { package }) => show(&out, &package),
        Some(Command::Scan { package }) => scan(&out, &package),
        Some(Command::History {
            package,
            sort,
            limit,
        }) => history(&out, &package, &sort, php_int(&limit).clamp(1, 100)),
        Some(Command::SelfUpdate { check }) => self_update(&out, check),
    };
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Split a "vendor/name" package argument into its two parts.
fn parse_package_name(package: &str) -> Option<(&str, &str)> {
    package
        .split_once('/')
        .filter(|(vendor, name)| !vendor.is_empty() && !name.is_empty())
}

/// PHP's `(int)` cast: leading integer, or 0.
fn php_int(s: &str) -> i64 {
    let s = s.trim_start();
    let end = s
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_digit() || (i == 0 && (c == '-' || c == '+'))))
        .map_or(s.len(), |(i, _)| i);
    s[..end].parse().unwrap_or(0)
}

fn parts<'a>(out: &Out, name: &'a str) -> Option<(&'a str, &'a str)> {
    let parts = parse_package_name(name);
    if parts.is_none() {
        out.error(&format!(
            "Invalid package name <comment>{name}</comment>. Expected format: vendor/name."
        ));
    }
    parts
}

/// `$value['key'] ?? null`: missing and null are the same thing.
fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key).filter(|v| !v.is_null())
}

/// `(string) ($value['key'] ?? '-')`.
fn field(value: &Value, key: &str) -> String {
    get(value, key).map_or("-".into(), text)
}

fn is_array(value: &Value) -> bool {
    value.is_object() || value.is_array()
}

fn show(out: &Out, name: &str) -> bool {
    let Some((vendor, package)) = parts(out, name) else {
        return false;
    };
    let response = match Client::new().get_package(vendor, package) {
        Ok(r) => r,
        Err(e) => {
            out.error(&e.message);
            return false;
        }
    };
    let data = get(&response, "data").unwrap_or(&response);

    out.two_column(
        "Package",
        &get(data, "composer_name").map_or(name.into(), text),
    );
    out.two_column("Description", &field(data, "description"));
    out.two_column(
        "Repository",
        &get(data, "canonical_repository_url")
            .or_else(|| get(data, "repository_url"))
            .map_or("-".into(), text),
    );
    // PHP truthiness: false, 0, "", "0", null and empty arrays are falsy.
    let abandoned = get(data, "is_abandoned").is_some_and(|v| match v {
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        _ => !matches!(text(v).as_str(), "" | "0"),
    });
    out.two_column("Abandoned", if abandoned { "yes" } else { "no" });
    out.two_column("Last scanned", &field(data, "last_scanned_at"));

    let Some(scan) = get(data, "latest_scan").filter(|s| is_array(s)) else {
        out.warn(&format!(
            "No completed scan yet for <comment>{name}</comment>. Run: plump scan {name}"
        ));
        return true;
    };
    let scores = get(scan, "scores")
        .filter(|s| is_array(s))
        .cloned()
        .unwrap_or(Value::Null);

    println!();
    out.two_column("Scanned at", &field(scan, "scanned_at"));
    out.two_column(
        "Reference",
        &get(scan, "reference_version")
            .or_else(|| get(scan, "reference_commit"))
            .map_or("-".into(), text),
    );
    out.two_column("Composite score", &field(&scores, "composite"));
    out.two_column("Security score", &field(&scores, "security"));
    out.two_column("Maintenance score", &field(&scores, "maintenance"));
    out.two_column("Ecosystem score", &field(&scores, "ecosystem"));
    true
}

fn scan(out: &Out, name: &str) -> bool {
    let Some((vendor, package)) = parts(out, name) else {
        return false;
    };
    match Client::new().trigger_scan(vendor, package) {
        Ok(r) if r.get("_http_status").and_then(Value::as_u64) == Some(202) => {
            out.info(&format!("Scan queued for <comment>{name}</comment>."));
            true
        }
        Ok(_) => {
            out.info(&format!(
                "Cached scan for <comment>{name}</comment> is already fresh."
            ));
            true
        }
        Err(e) => {
            out.error(&e.message);
            false
        }
    }
}

fn history(out: &Out, name: &str, sort: &str, page_size: i64) -> bool {
    let Some((vendor, package)) = parts(out, name) else {
        return false;
    };
    let response = match Client::new().get_history(vendor, package, sort, page_size) {
        Ok(r) => r,
        Err(e) => {
            out.error(&e.message);
            return false;
        }
    };
    let scans: Vec<&Value> = match get(&response, "data") {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(Value::Object(o)) => o.values().collect(),
        _ => vec![],
    };
    if scans.is_empty() {
        out.warn(&format!("No scan history for <comment>{name}</comment>."));
        return true;
    }

    let rows: Vec<Vec<String>> = scans
        .iter()
        .map(|scan| {
            let scan = if is_array(scan) { scan } else { &Value::Null };
            let scores = get(scan, "scores")
                .filter(|s| is_array(s))
                .unwrap_or(&Value::Null);
            vec![
                field(scan, "id"),
                field(scan, "scanned_at"),
                field(scan, "reference_version"),
                field(scores, "composite"),
                field(scores, "security"),
                field(scores, "maintenance"),
                field(scores, "ecosystem"),
            ]
        })
        .collect();

    out.table(
        &[
            "ID",
            "Scanned at",
            "Version",
            "Composite",
            "Security",
            "Maintenance",
            "Ecosystem",
        ],
        &rows,
    );
    out.info(&format!(
        "{} scan(s) for <comment>{name}</comment>.",
        rows.len()
    ));
    true
}

fn self_update(out: &Out, check: bool) -> bool {
    let current = env!("CARGO_PKG_VERSION");
    out.info(&format!("Current version: <comment>{current}</comment>"));

    let releases = match self_update::backends::github::Update::configure()
        .repo_owner(REPO_OWNER)
        .repo_name(REPO_NAME)
        .bin_name("plump")
        .current_version(current)
        .build()
        .and_then(|u| u.get_latest_release())
    {
        Ok(r) => r,
        Err(e) => {
            out.error(&format!("Failed to fetch latest release from GitHub: {e}"));
            return false;
        }
    };
    let Some(release) = releases.latest() else {
        out.error("Invalid release data from GitHub.");
        return false;
    };
    let latest = release.version().trim_start_matches('v').to_string();

    if !self_update::version::bump_is_greater(current, &latest).unwrap_or(false) {
        out.info("You are already using the latest version.");
        return true;
    }
    out.info(&format!(
        "A new version is available: <comment>{latest}</comment>"
    ));
    if check {
        return true;
    }

    let target = self_update::get_target();
    let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
    let asset_name = format!("{REPO_NAME}-{latest}-{target}.{ext}");
    let Some(asset) = release.assets().iter().find(|a| a.name() == asset_name) else {
        out.error(&format!(
            "Release asset {asset_name} not found in the latest release."
        ));
        return false;
    };

    let result = (|| -> Result<(), String> {
        let tmp = std::env::temp_dir().join(format!("plump_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        let archive = tmp.join(&asset_name);
        out.task("Downloading update", || {
            let mut file = std::fs::File::create(&archive).map_err(|e| e.to_string())?;
            self_update::Download::from_url(asset.download_url())
                .request_header("Accept", "application/octet-stream")
                .download_to(&mut file)
                .map_err(|e| format!("Failed to download the update: {e}"))
        })?;
        let bin = format!("plump{}", std::env::consts::EXE_SUFFIX);
        let replaced = out.task("Replacing binary", || {
            self_update::Extract::from_source(&archive)
                .extract_file(&tmp, &bin)
                .map_err(|e| format!("Failed to extract the update: {e}"))?;
            self_replace::self_replace(tmp.join(&bin))
                .map_err(|e| format!("Failed to replace the binary: {e}"))
        });
        let _ = std::fs::remove_dir_all(&tmp);
        replaced
    })();

    if let Err(e) = result {
        out.error(&e);
        return false;
    }
    println!();
    out.info(&format!(
        "Successfully updated to <comment>{latest}</comment>."
    ));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_a_valid_vendor_name_package_argument() {
        assert_eq!(parse_package_name("vendor/pkg"), Some(("vendor", "pkg")));
        assert_eq!(parse_package_name("vendor"), None);
        assert_eq!(parse_package_name("/pkg"), None);
        assert_eq!(parse_package_name("vendor/"), None);
        assert_eq!(parse_package_name("a/b/c"), Some(("a", "b/c")));
    }

    #[test]
    fn casts_limit_like_php() {
        assert_eq!(php_int("20"), 20);
        assert_eq!(php_int("50abc"), 50);
        assert_eq!(php_int("abc"), 0);
        assert_eq!(php_int("-5"), -5);
    }
}
