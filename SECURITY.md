# Security Policy — ProjMedic

ProjMedic is an offline Adobe Premiere Pro (`.prproj`) inspector, smart relinker, cache analyzer, and non-destructive repair tool built in pure Rust with `#![forbid(unsafe_code)]`.

## Supported Versions

| Version | Security Support |
| --- | --- |
| `1.0.x` (`main`) | Supported |
| Older snapshots | Unsupported — upgrade to the latest release or build from `main` |

## Security Boundaries & Safe Defaults

- **Memory Safety & Offline Execution:** `#![forbid(unsafe_code)]` is enforced in `Cargo.toml`, with zero network clients, zero telemetry, and zero cloud uploads.
- **Non-Destructive Repair Guarantees:**
  - `projmedic repair` refuses to overwrite the original `.prproj` file (`ProjMedicError::UnsafeOutputPath`), stages and verifies the repaired copy before persist, writes a verified timestamped backup, and emits changes to a separate output file (`<stem>_repaired.prproj`).
  - Automatic relinking defaults to `--min-confidence high`, and `--dry-run` previews planned changes with zero disk writes.
- **Untrusted Project & Report Safety:**
  - Handles malformed/corrupt gzip and non-Premiere XML inputs cleanly without panicking, and defends against cyclic sequence references.
  - All HTML reports escape untrusted clip names, XML values, and filesystem paths against XSS (verified in `tests/integration_core.rs`).
- **Minimal Attack Surface Option:** Headless/CI environments can compile strictly without GUI dependencies via `cargo build --no-default-features`.

## Reporting a Vulnerability

Please do **not** open a public GitHub issue for security vulnerabilities (such as gzip decompression bombs/DoS, XML/HTML injection in reports, or path-safety bugs in repair/backup handling).

Report vulnerabilities privately via **GitHub Security Advisories**:
<https://github.com/byahmadammar/projmedic/security/advisories/new>

Please include:
- ProjMedic version (`projmedic --version`) and OS/architecture
- Minimal synthetic `.prproj` or reproduction steps
- Expected vs. observed behavior

We aim to acknowledge reports within **48 hours** and publish fixes with regression tests in `tests/`.

## Release Verification Procedure

Every tagged GitHub Release ships per-archive `.sha256` sidecars, a consolidated `SHA256SUMS.txt`, a CycloneDX 1.5 JSON SBOM (`projmedic-v<version>-sbom.cdx.json`), and GitHub SLSA Build Provenance attestations.

### 1. Verify Archive Integrity (`SHA-256`)

Windows (PowerShell):
```powershell
$expected = (Get-Content .\projmedic-v1.0.0-x86_64-pc-windows-msvc.zip.sha256).Split(' ')[0].Trim().ToLowerInvariant()
$actual = (Get-FileHash .\projmedic-v1.0.0-x86_64-pc-windows-msvc.zip -Algorithm SHA256).Hash.ToLowerInvariant()
if ($actual -ne $expected) { throw "SHA-256 mismatch: $actual != $expected" }
Write-Host "SHA-256 verified: $actual"
```

Linux:
```bash
sha256sum -c SHA256SUMS.txt --ignore-missing
```

### 2. Verify SLSA Build Provenance (`gh`)

```bash
gh attestation verify projmedic-v1.0.0-x86_64-pc-windows-msvc.zip --repo byahmadammar/projmedic
```

### 3. Inspect Dependency Inventory (SBOM)

Inspect `projmedic-v<version>-sbom.cdx.json` to audit every transitive Rust crate and SPDX license included in the release.
