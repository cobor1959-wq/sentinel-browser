---
name: check-dependencies
description: Check a public GitHub repository's dependencies for known vulnerabilities (CVEs, security advisories, outdated packages) and say what to upgrade.
tools: [check_dependencies, github_read, create, finish]
---
# Check dependencies

## Read
1. The app has already run check_dependencies: it read the lock files and asked OSV.dev about every exact locked version. Trust its list; never add a vulnerability from memory.
2. If it found no lock file at the top level, call check_dependencies once with the folder that holds it (backend, app, packages/web) when the repository's listing shows one.

## Result
- No vulnerabilities: only the **reply**, saying how many packages were checked and that none has a known vulnerability, and that this covers known advisories only.
- Otherwise one **sheet**, one row per vulnerable package: Package (text), Version (text), Advisory (text, the id with its CVE), Severity (tag), Fixed in (text), What it is (text, at most 80 characters). Critical and high first.
- The **reply**: a headline with the count ("3 packages need upgrades"), and the one upgrade that matters most with its fixed version. Say that a listed vulnerability may not be reachable from the project's own code.
