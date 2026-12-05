//! Lock files read as package lists for a vulnerability lookup: which
//! packages, at which exact versions, from which ecosystem. Pure parsing,
//! no I/O; the GitHub reader fetches the files and OSV.dev answers.
use serde_json::Value;

/// One locked package: its OSV ecosystem, name and exact version.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) struct Package {
    pub ecosystem: &'static str,
    pub name: String,
    pub version: String,
}

/// Lock and pin files the check reads, in the order it prefers them. A
/// manifest without exact versions (Cargo.toml, package.json) is not read:
/// a vulnerability lookup needs the version actually installed.
pub(crate) const LOCK_FILES: [&str; 10] = [
    "Cargo.lock",
    "package-lock.json",
    "pnpm-lock.yaml",
    "poetry.lock",
    "uv.lock",
    "requirements.txt",
    "go.sum",
    "Gemfile.lock",
    "composer.lock",
    "yarn.lock",
];

/// Most packages one check sends; a monorepo's lock file can list tens of
/// thousands.
pub(crate) const MAX_PACKAGES: usize = 3_000;

/// The packages `file` (a name from [`LOCK_FILES`]) locks.
pub(crate) fn parse(file: &str, text: &str) -> Vec<Package> {
    let mut packages = match file {
        "Cargo.lock" => toml_packages(text, "crates.io", true),
        "poetry.lock" | "uv.lock" => toml_packages(text, "PyPI", false),
        "package-lock.json" => npm_lock(text),
        "pnpm-lock.yaml" => pnpm_lock(text),
        "requirements.txt" => requirements(text),
        "go.sum" => go_sum(text),
        "Gemfile.lock" => gemfile_lock(text),
        "composer.lock" => composer_lock(text),
        "yarn.lock" => yarn_lock(text),
        _ => Vec::new(),
    };
    packages.retain(|package| plausible(&package.name) && plausible(&package.version));
    packages.sort();
    packages.dedup();
    packages.truncate(MAX_PACKAGES);
    packages
}

fn plausible(text: &str) -> bool {
    !text.is_empty() && text.len() <= 214 && !text.chars().any(|c| c.is_control() || c == ' ')
}

fn unquote(value: &str) -> String {
    value.trim().trim_matches('"').trim_matches('\'').to_owned()
}

/// `[[package]]` tables with `name` and `version` (Cargo, Poetry, uv). Cargo
/// packages with no `source` are the workspace's own crates.
fn toml_packages(text: &str, ecosystem: &'static str, need_source: bool) -> Vec<Package> {
    let mut out = Vec::new();
    let mut current: Option<(Option<String>, Option<String>, bool)> = None;
    let mut flush = |current: &mut Option<(Option<String>, Option<String>, bool)>| {
        if let Some((Some(name), Some(version), sourced)) = current.take() {
            if sourced || !need_source {
                out.push(Package {
                    ecosystem,
                    name,
                    version,
                });
            }
        }
    };
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            flush(&mut current);
            if line == "[[package]]" {
                current = Some((None, None, false));
            }
            continue;
        }
        let Some(entry) = current.as_mut() else {
            continue;
        };
        if let Some((key, value)) = line.split_once('=') {
            match key.trim() {
                "name" => entry.0 = Some(unquote(value)),
                "version" => entry.1 = Some(unquote(value)),
                "source" => entry.2 = unquote(value).starts_with("registry+"),
                _ => {}
            }
        }
    }
    flush(&mut current);
    out
}

/// npm's lock file, version 2 and 3 (`packages`) or 1 (`dependencies`).
fn npm_lock(text: &str) -> Vec<Package> {
    let Ok(lock) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(packages) = lock["packages"].as_object() {
        for (path, entry) in packages {
            let Some(name) = path
                .rsplit("node_modules/")
                .next()
                .filter(|_| path.contains("node_modules/") && entry["link"] != true)
            else {
                continue;
            };
            let name = entry["name"].as_str().unwrap_or(name);
            if let Some(version) = entry["version"].as_str() {
                out.push(Package {
                    ecosystem: "npm",
                    name: name.to_owned(),
                    version: version.to_owned(),
                });
            }
        }
    } else if let Some(dependencies) = lock["dependencies"].as_object() {
        fn walk(dependencies: &serde_json::Map<String, Value>, out: &mut Vec<Package>, depth: u8) {
            for (name, entry) in dependencies {
                if let Some(version) = entry["version"].as_str() {
                    out.push(Package {
                        ecosystem: "npm",
                        name: name.clone(),
                        version: version.to_owned(),
                    });
                }
                if depth < 8 {
                    if let Some(nested) = entry["dependencies"].as_object() {
                        walk(nested, out, depth + 1);
                    }
                }
            }
        }
        walk(dependencies, &mut out, 0);
    }
    out.retain(|package| semver_like(&package.version));
    out
}

fn semver_like(version: &str) -> bool {
    version.starts_with(|c: char| c.is_ascii_digit())
}

/// pnpm's lock file: keys under `packages:` such as `/name@1.2.3:`,
/// `name@1.2.3:` or `'@scope/name@1.2.3(peer@4.5.6)':`.
fn pnpm_lock(text: &str) -> Vec<Package> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if !line.starts_with(' ') {
            inside = line.trim_end() == "packages:" || line.trim_end() == "snapshots:";
            continue;
        }
        if !inside || line.starts_with("    ") {
            continue;
        }
        let key = line.trim().trim_end_matches(':');
        let key = key
            .trim_matches('\'')
            .trim_matches('"')
            .trim_start_matches('/');
        let key = key.split('(').next().unwrap_or_default();
        let Some(at) = key.rfind('@').filter(|at| *at > 0) else {
            // pnpm 5 and 6 wrote `/name/1.2.3`.
            if let Some((name, version)) = key.rsplit_once('/') {
                if semver_like(version) && !name.is_empty() {
                    out.push(Package {
                        ecosystem: "npm",
                        name: name.to_owned(),
                        version: version.to_owned(),
                    });
                }
            }
            continue;
        };
        let (name, version) = (&key[..at], &key[at + 1..]);
        if semver_like(version) {
            out.push(Package {
                ecosystem: "npm",
                name: name.to_owned(),
                version: version.to_owned(),
            });
        }
    }
    out
}

/// `name==1.2.3` pins; ranges and unpinned lines cannot be looked up.
fn requirements(text: &str) -> Vec<Package> {
    text.lines()
        .filter_map(|line| {
            let line = line.split('#').next()?.split(';').next()?.trim();
            let (name, version) = line.split_once("==")?;
            let name = name.split('[').next()?.trim();
            let version = version.split([',', ' ']).next()?.trim();
            (!name.starts_with('-') && semver_like(version)).then(|| Package {
                ecosystem: "PyPI",
                name: name.to_owned(),
                version: version.to_owned(),
            })
        })
        .collect()
}

/// `module v1.2.3 h1:...` lines; the `/go.mod` hashes repeat a module.
fn go_sum(text: &str) -> Vec<Package> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let module = words.next()?;
            let version = words.next()?;
            let version = version.strip_suffix("/go.mod").unwrap_or(version);
            let version = version.strip_suffix("+incompatible").unwrap_or(version);
            version.starts_with('v').then(|| Package {
                ecosystem: "Go",
                name: module.to_owned(),
                version: version.to_owned(),
            })
        })
        .collect()
}

/// The `specs:` of a Gemfile.lock: four spaces, `name (1.2.3)`.
fn gemfile_lock(text: &str) -> Vec<Package> {
    text.lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("    ")?;
            if rest.starts_with(' ') {
                return None;
            }
            let (name, version) = rest.split_once(" (")?;
            let version = version.trim_end_matches(')');
            let version = version.split('-').next()?;
            semver_like(version).then(|| Package {
                ecosystem: "RubyGems",
                name: name.to_owned(),
                version: version.to_owned(),
            })
        })
        .collect()
}

fn composer_lock(text: &str) -> Vec<Package> {
    let Ok(lock) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    ["packages", "packages-dev"]
        .into_iter()
        .flat_map(|key| lock[key].as_array().cloned().unwrap_or_default())
        .filter_map(|entry| {
            let name = entry["name"].as_str()?;
            let version = entry["version"].as_str()?.trim_start_matches('v');
            semver_like(version).then(|| Package {
                ecosystem: "Packagist",
                name: name.to_owned(),
                version: version.to_owned(),
            })
        })
        .collect()
}

/// Classic and Berry yarn.lock: a `"name@range", name@range:` header, then
/// an indented `version "1.2.3"` (or `version: 1.2.3`).
fn yarn_lock(text: &str) -> Vec<Package> {
    let mut out = Vec::new();
    let mut name: Option<String> = None;
    for line in text.lines() {
        if !line.starts_with(' ') && line.ends_with(':') && !line.starts_with('#') {
            let first = line
                .trim_end_matches(':')
                .split(',')
                .next()
                .unwrap_or_default()
                .trim()
                .trim_matches('"');
            name = first
                .rfind('@')
                .filter(|at| *at > 0)
                .map(|at| first[..at].to_owned());
            continue;
        }
        let trimmed = line.trim();
        if let Some(version) = trimmed
            .strip_prefix("version ")
            .or_else(|| trimmed.strip_prefix("version: "))
        {
            if let Some(name) = name.take() {
                let version = unquote(version);
                if semver_like(&version) {
                    out.push(Package {
                        ecosystem: "npm",
                        name,
                        version,
                    });
                }
            }
        }
    }
    out
}

/// One known vulnerability, as the reply states it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Advisory {
    pub id: String,
    pub aliases: Vec<String>,
    pub summary: String,
    pub severity: Option<String>,
    /// The first version that fixes it, per affected package name.
    pub fixed: Vec<(String, String)>,
}

/// An OSV record (`GET /v1/vulns/{id}`) reduced to what the reply says.
pub(crate) fn advisory(record: &Value) -> Advisory {
    let text = |value: &Value| {
        value
            .as_str()
            .map(|text| text.replace(['\n', '\r'], " ").trim().to_owned())
            .unwrap_or_default()
    };
    let mut summary = text(&record["summary"]);
    if summary.is_empty() {
        summary = text(&record["details"]);
    }
    if let Some((end, _)) = summary.char_indices().nth(200) {
        summary.truncate(end);
        summary.push('…');
    }
    let severity = record["database_specific"]["severity"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| {
            record["severity"]
                .as_array()?
                .iter()
                .find_map(|entry| entry["score"].as_str().map(cvss_band))
        });
    let mut fixed = Vec::new();
    for affected in record["affected"].as_array().into_iter().flatten() {
        let name = text(&affected["package"]["name"]);
        for range in affected["ranges"].as_array().into_iter().flatten() {
            for event in range["events"].as_array().into_iter().flatten() {
                if let Some(version) = event["fixed"].as_str() {
                    if !fixed
                        .iter()
                        .any(|(n, v): &(String, String)| *n == name && v == version)
                    {
                        fixed.push((name.clone(), version.to_owned()));
                    }
                }
            }
        }
    }
    Advisory {
        id: text(&record["id"]),
        aliases: record["aliases"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|alias| alias.as_str().map(str::to_owned))
            .filter(|alias| alias.starts_with("CVE-"))
            .take(3)
            .collect(),
        summary,
        severity,
        fixed,
    }
}

/// A CVSS vector's band. Only the vector is given, so its base metrics are
/// read roughly: network reach with high impact is high, and so on.
fn cvss_band(vector: &str) -> String {
    if !vector.starts_with("CVSS:") {
        return vector.to_owned();
    }
    let metric = |key: &str| {
        vector
            .split('/')
            .find_map(|part| part.strip_prefix(key))
            .unwrap_or("")
    };
    let high = ["C:H", "I:H", "A:H"]
        .iter()
        .filter(|m| vector.contains(*m))
        .count();
    let band = match (metric("AV:"), high) {
        ("N", 2..) => "CRITICAL",
        ("N", 1) | ("A", 2..) => "HIGH",
        (_, 1..) => "MODERATE",
        _ => "LOW",
    };
    band.to_owned()
}

/// The first fixed version that is newer than `current`, when the record
/// names one for this package.
pub(crate) fn fix_for(advisory: &Advisory, package: &Package) -> Option<String> {
    let mut versions: Vec<&String> = advisory
        .fixed
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case(&package.name))
        .map(|(_, version)| version)
        .filter(|version| newer(version, &package.version))
        .collect();
    versions.sort_by(|a, b| compare(a, b));
    versions.first().map(|version| (*version).clone())
}

fn numbers(version: &str) -> Vec<u64> {
    version
        .trim_start_matches('v')
        .split(['.', '-', '+'])
        .map_while(|part| part.parse::<u64>().ok())
        .collect()
}

fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    numbers(a).cmp(&numbers(b))
}

fn newer(candidate: &str, current: &str) -> bool {
    compare(candidate, current) == std::cmp::Ordering::Greater
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn names(packages: &[Package]) -> Vec<String> {
        packages
            .iter()
            .map(|p| format!("{}:{}@{}", p.ecosystem, p.name, p.version))
            .collect()
    }

    #[test]
    fn cargo_lock_skips_the_workspace_crates() {
        let lock = "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\n \"serde\",\n]\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.200\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"x\"\n\n[[package]]\nname = \"git-dep\"\nversion = \"0.2.0\"\nsource = \"git+https://example.com/x\"\n";
        assert_eq!(
            names(&parse("Cargo.lock", lock)),
            ["crates.io:serde@1.0.200"]
        );
    }

    #[test]
    fn npm_locks_of_every_version() {
        let v3 = json!({"lockfileVersion": 3, "packages": {
            "": {"name": "app", "version": "1.0.0"},
            "node_modules/lodash": {"version": "4.17.20"},
            "node_modules/a/node_modules/@scope/b": {"version": "2.0.0"},
            "node_modules/linked": {"link": true, "resolved": "../x"}
        }});
        assert_eq!(
            names(&parse("package-lock.json", &v3.to_string())),
            ["npm:@scope/b@2.0.0", "npm:lodash@4.17.20"]
        );
        let v1 = json!({"dependencies": {"minimist": {"version": "1.2.0", "dependencies": {"x": {"version": "0.1.0"}}}}});
        assert_eq!(
            names(&parse("package-lock.json", &v1.to_string())),
            ["npm:minimist@1.2.0", "npm:x@0.1.0"]
        );
    }

    #[test]
    fn pnpm_yarn_python_go_ruby_php() {
        let pnpm = "lockfileVersion: '9.0'\n\nimporters:\n  .:\n    dependencies:\n      a:\n        specifier: ^1\n\npackages:\n\n  '@scope/b@2.1.0':\n    resolution: {integrity: x}\n\n  lodash@4.17.21:\n    resolution: {integrity: y}\n\nsnapshots:\n\n  react-dom@18.2.0(react@18.2.0):\n    dependencies: {}\n";
        assert_eq!(
            names(&parse("pnpm-lock.yaml", pnpm)),
            [
                "npm:@scope/b@2.1.0",
                "npm:lodash@4.17.21",
                "npm:react-dom@18.2.0"
            ]
        );
        let yarn = "# yarn lockfile v1\n\n\"@babel/core@^7.0.0\", \"@babel/core@^7.1.0\":\n  version \"7.22.5\"\n  resolved \"x\"\n\nleft-pad@^1.0.0:\n  version \"1.3.0\"\n";
        assert_eq!(
            names(&parse("yarn.lock", yarn)),
            ["npm:@babel/core@7.22.5", "npm:left-pad@1.3.0"]
        );
        let req = "# deps\nrequests==2.19.0  # pinned\nDjango[argon2]==3.2.1; python_version>'3'\nflask>=2\n-r other.txt\n";
        assert_eq!(
            names(&parse("requirements.txt", req)),
            ["PyPI:Django@3.2.1", "PyPI:requests@2.19.0"]
        );
        let go = "golang.org/x/net v0.7.0 h1:a=\ngolang.org/x/net v0.7.0/go.mod h1:b=\n";
        assert_eq!(names(&parse("go.sum", go)), ["Go:golang.org/x/net@v0.7.0"]);
        let gem = "GEM\n  remote: https://rubygems.org/\n  specs:\n    rack (2.2.3)\n      x (>= 1)\n    nokogiri (1.13.0-x86_64-linux)\n";
        assert_eq!(
            names(&parse("Gemfile.lock", gem)),
            ["RubyGems:nokogiri@1.13.0", "RubyGems:rack@2.2.3"]
        );
        let php = json!({"packages": [{"name": "guzzlehttp/guzzle", "version": "v7.4.0"}]});
        assert_eq!(
            names(&parse("composer.lock", &php.to_string())),
            ["Packagist:guzzlehttp/guzzle@7.4.0"]
        );
        let poetry = "[[package]]\nname = \"jinja2\"\nversion = \"2.10\"\n\n[metadata]\nlock-version = \"2.0\"\n";
        assert_eq!(names(&parse("poetry.lock", poetry)), ["PyPI:jinja2@2.10"]);
    }

    #[test]
    fn advisories_name_their_fix_and_severity() {
        let record = json!({
            "id": "GHSA-xxxx",
            "aliases": ["CVE-2021-1", "PYSEC-1"],
            "summary": "Prototype pollution in lodash",
            "database_specific": {"severity": "HIGH"},
            "affected": [{"package": {"name": "lodash", "ecosystem": "npm"},
                "ranges": [{"type": "SEMVER", "events": [{"introduced": "0"}, {"fixed": "4.17.21"}]}]}]
        });
        let advisory = advisory(&record);
        assert_eq!(advisory.aliases, ["CVE-2021-1"]);
        assert_eq!(advisory.severity.as_deref(), Some("HIGH"));
        let package = Package {
            ecosystem: "npm",
            name: "lodash".into(),
            version: "4.17.20".into(),
        };
        assert_eq!(fix_for(&advisory, &package).as_deref(), Some("4.17.21"));
        assert_eq!(
            cvss_band("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H"),
            "CRITICAL"
        );
    }
}
