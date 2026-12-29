<p align="center">
  <img src="assets/banner.svg" alt="ProjMedic — Offline Adobe Premiere Pro (.prproj) Inspector &amp; Safe Repair Toolkit" width="100%" />
</p>

<p align="center">
  <strong>Offline Adobe Premiere Pro (<code>.prproj</code>) inspector, smart relinker, media cache analyzer &amp; safe non-destructive repair toolkit — fast Rust CLI + native <code>egui</code> GUI with Arabic RTL.</strong><br/>
  <strong>أداة سريعة بلغة Rust لفحص وإصلاح مشاريع أدوبي بريمير برو (<code>.prproj</code>) دون فتح البرنامج — بواجهة سطر أوامر وواجهة رسومية (<code>egui</code>) تدعم العربية الكاملة (RTL).</strong>
</p>

<p align="center">
  <a href="https://github.com/byahmadammar/projmedic/releases/latest"><img src="https://img.shields.io/badge/Release-v1.1.0-0067c0?style=for-the-badge" alt="Release v1.1.0" /></a>
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/Rust-1.95%2B-orange?style=for-the-badge&logo=rust&logoColor=white" alt="Rust 1.95+" /></a>
  <a href="#license"><img src="https://img.shields.io/badge/License-MIT%20%2F%20Apache--2.0-yellow?style=for-the-badge" alt="License: MIT / Apache-2.0" /></a>
  <a href="https://github.com/byahmadammar/projmedic/actions"><img src="https://img.shields.io/github/actions/workflow/status/byahmadammar/projmedic/ci.yml?style=for-the-badge&label=CI" alt="CI Status" /></a>
  <a href="#-العربية"><img src="https://img.shields.io/badge/egui_GUI-Arabic_RTL-38bdf8?style=for-the-badge" alt="egui GUI Arabic RTL" /></a>
  <a href="#verification--quality"><img src="https://img.shields.io/badge/Clippy-0%20warnings-22c55e?style=for-the-badge" alt="Clippy 0 warnings" /></a>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/unsafe-forbid-10b981?style=for-the-badge" alt="unsafe forbid" /></a>
</p>

<p align="center">
  <strong>Language / اللغة:</strong> <a href="#-english">English</a> · <a href="#-العربية">العربية</a>
</p>

---

## <a id="-english"></a>English

### Overview

**ProjMedic** is a fast, zero-unsafe Rust CLI and native `egui` desktop GUI built for video editors, assistant editors, DITs, and post-production pipelines. It reads Adobe Premiere Pro `.prproj` files (both standard gzip-compressed XML and uncompressed XML) completely offline—without launching Premiere Pro—and helps you diagnose broken media links, discover duplicate or unused footage, audit media cache bloat, export shareable HTML/Markdown/JSON reports, and generate a **safe, non-destructive repaired `.prproj` copy** with a cryptographically verified backup.

### Screenshots

#### Aegis Native Desktop GUI — Fluent Light (`--theme light`, default)
![ProjMedic Fluent Light Desktop GUI](docs/screenshots/projmedic-gui-light.png)

#### Aegis Native Desktop GUI — Neutral Graphite Dark (`--theme dark`)
![ProjMedic Neutral Graphite Dark Desktop GUI](docs/screenshots/projmedic-gui-dark.png)

#### Full Arabic (`العربية`) RTL Desktop GUI (`--lang ar`)
![ProjMedic Arabic RTL Desktop GUI](docs/screenshots/projmedic-gui-arabic-rtl.png)

#### Zero-JS Strict-CSP Offline HTML5 Diagnostics Report
![ProjMedic Offline HTML5 Diagnostics Report](docs/screenshots/projmedic-html-report.png)

### Key Features

| Capability | Details |
| --- | --- |
| **Offline / Missing Media Detection** | Parses `<Media>` objects directly from gzipped or plain `.prproj` XML, handles Windows (`\\?\C:\...`), macOS (`/Volumes/...`), Linux, and relative paths, preserves exact original paths, and automatically excludes Premiere synthetic assets (Color Mattes, Black Video, Bars & Tone, Adjustment Layers). |
| **Smart Relink Suggestions** | Parallel disk indexer (`walkdir` + `rayon`) with multi-signal confidence scoring (`Exact`, `High`, `Medium`, `Low`): fast **partial BLAKE3 hash** (head 64 KiB + middle 64 KiB + tail 64 KiB + byte length), exact file size, exact/case-insensitive filename, proxy/transcode stem matching, and trailing parent-folder suffix similarity (to disambiguate camera cards like `CamA/C0001.MP4` vs `CamB/C0001.MP4`). |
| **Project Fingerprints** | Create a lightweight `.projmedic.json` sidecar manifest while a project is healthy so renamed **and** moved media files can later be relinked with **100% Exact** partial-hash accuracy. |
| **Duplicate & Unused Media Report** | Detects **Exact Path** XML duplicates, **Identical Content** duplicates on disk (confirmed by partial + full BLAKE3 hash, with reclaimable disk space calculation), **Same Filename** collisions, and **Unused Media** by traversing Premiere's full `Sequence → TrackGroup → ClipTrack → TrackItem → SubClip → Clip → MediaSource → Media` reference graph (including nested sequences). |
| **Media Cache Size Report** | Read-only discovery and size breakdown across OS Adobe Common folders (`Media Cache Files`, `Media Cache`, `Peak Files`, `Team Projects Cache`, `Analyzer Cache`), project-local folders (`Video Previews`, `Audio Previews`, `Auto-Save`, `Motion Graphics Template Media`), scratch paths found in `.prproj` XML, and custom directories—categorized by `.cfa`, `.pek`, `.ims`/`.mcdb`, previews, and auto-saves with project-stem matching. |
| **Safe Non-Destructive Repair** | **Never overwrites your original `.prproj`.** Creates a timestamped backup verified with a full BLAKE3 checksum, patches only targeted `<ActualMediaFilePath>`, `<FilePath>`, and `<RelativePath>` XML byte spans (preserving 100% of untouched Adobe XML, attributes, GUIDs, and CDATA verbatim), writes atomically via temp-file + rename preserving gzip compression, and re-parses the output to verify integrity. |
| **Zero-JS Strict-CSP HTML / Markdown / JSON Reports** | Self-contained offline HTML5 diagnostics report with **zero JavaScript**, strict Content-Security-Policy (`default-src 'none'; style-src 'unsafe-inline'; img-src data:;`), pure-CSS Light/Dark theme toggle (`prefers-color-scheme`), health gauge, cache breakdown bars, zero external CDN dependencies, plus clean GitHub-Flavored Markdown and JSON in both **English (`LTR`)** and **Arabic (`RTL`)**. |
| **Aegis Native `egui` Desktop GUI + Arabic RTL** | Crisp **Fluent Light** (default) and **Neutral Graphite Dark** themes selectable via `--theme light\|dark` or the header toggle, `NavigationView` sidebar, drag-and-drop `.prproj` and folder loading, non-blocking background workers, per-clip suggestion picker / manual browse override, and instant **English (LTR) ↔ العربية (RTL)** layout flipping with Unicode Bidi (`UAX #9`) + `HarfRust` Arabic shaping. |

### Safety Guarantees & Security Hardening

1. **Refuses in-place overwrites:** Any repair target resolving to the original `.prproj` file is rejected with `UnsafeOutputPath`.
2. **Verified backup before writing:** A timestamped backup (`<project>.backup-YYYYMMDD-HHMMSS.prproj`) is created atomically and verified against the original file's full BLAKE3 hash.
3. **Surgical byte-span XML patching:** Instead of deserializing and re-serializing Premiere Pro's complex proprietary XML schema, ProjMedic patches only the exact byte ranges of relinked path tags with proper XML entity escaping.
4. **Post-write validation:** Every repaired `.prproj` is immediately decompressed and re-parsed to confirm well-formed XML and verify every applied relink path.
5. **Dry-run preview:** Pass `--dry-run` (or click **Preview Dry-Run** in the GUI) to verify every planned XML edit before writing a single byte.
6. **Bounded XML & decompression hardening:** Enforces a 512 MiB decompressed XML ceiling (`MAX_PRPROJ_XML_BYTES`) and a `MAX_XML_DEPTH = 2048` element nesting ceiling to reject gzip and XML nesting bombs cleanly, alongside UTF-8 char-boundary-safe path redaction (`redact_path_str`).
7. **BiDi / ANSI / control-character sanitization:** Centralized presentation sanitizer (`src/core/sanitize.rs`) neutralizes Unicode BiDi Trojan-Source overrides/isolates (`U+202A..=U+202E`, `U+2066..=U+2069`, `U+200E..=U+200F`, `U+061C`), 7-bit/8-bit ANSI/OSC/VT100 terminal escapes, and C0/C1/NUL controls across CLI output (`NO_COLOR`-compliant), GUI labels, and HTML/Markdown reports without mutating real filesystem `PathBuf` values.

---

### Installation & Building

#### Scoop (Windows — recommended)
```powershell
scoop bucket add byahmadammar https://github.com/byahmadammar/scoop-bucket
scoop install byahmadammar/projmedic
```

#### Prebuilt Releases (Windows & Linux)
Download verified archives from [GitHub Releases](https://github.com/byahmadammar/projmedic/releases/latest) (Windows x64 `projmedic.exe` + `projmedic-gui.exe`, Linux x64 headless CLI `projmedic`, `.sha256` sidecars, `SHA256SUMS.txt`, CycloneDX SBOM, and SLSA build provenance attestations — see [`SECURITY.md`](SECURITY.md) for verification commands).

#### Build from Source
Requires **Rust 1.95+** (Edition 2024).

```bash
# Build both the CLI (`projmedic`) and the native egui GUI (`projmedic-gui`)
cargo build --release

# Or build headless CLI-only (no GUI dependencies)
cargo build --release --no-default-features --bin projmedic
```

Binaries are output to:
- `target/release/projmedic` — CLI (also supports `projmedic gui`)
- `target/release/projmedic-gui` — standalone desktop GUI launcher

---

### CLI Quick Start

#### 1. Inspect a Premiere Pro project
```bash
projmedic inspect /path/to/MyEdit.prproj \
  --search-dir /Volumes/FootageRAID \
  --search-dir /Volumes/BackupSSD
```

#### 2. Inspect in Arabic or export JSON / Markdown / HTML
```bash
# Terminal summary in Arabic
projmedic inspect MyEdit.prproj -s /media/raid --lang ar

# Export self-contained Zero-JS strict-CSP Arabic RTL HTML report
projmedic report MyEdit.prproj \
  --search-dir /media/raid \
  --format html \
  --lang ar \
  --output MyEdit_report_ar.html

# Export English Markdown report
projmedic report MyEdit.prproj \
  --search-dir /media/raid \
  --format markdown \
  --lang en \
  --output MyEdit_report.md
```

#### 3. Snapshot a healthy project fingerprint (for future renamed-file relinking)
```bash
projmedic fingerprint MyEdit.prproj --output MyEdit.projmedic.json
```

Later, if footage is moved **and renamed**, pass `--fingerprint`:
```bash
projmedic inspect MyEdit.prproj -s /new/archive --fingerprint MyEdit.projmedic.json
```

#### 4. Safe non-destructive repair (dry-run first, then write safe copy + backup)
```bash
# Preview planned relinks without writing any files
projmedic repair MyEdit.prproj -s /media/raid --dry-run

# Create verified backup + repaired copy + HTML audit trail
projmedic repair MyEdit.prproj \
  --search-dir /media/raid \
  --min-confidence high \
  --output MyEdit_repaired.prproj \
  --backup-dir ./backups \
  --report-html ./MyEdit_repair_audit.html
```

#### 5. Media Cache size audit
```bash
projmedic cache --project MyEdit.prproj --cache-dir /mnt/scratch/AdobeCache
```

#### 6. Launch the desktop GUI (`--lang en|ar`, `--theme light|dark`)
```bash
# Launch in Fluent Light (default) or Neutral Graphite Dark theme
projmedic gui MyEdit.prproj --search-dir /media/raid --lang en --theme light
projmedic gui MyEdit.prproj --search-dir /media/raid --lang en --theme dark
projmedic gui MyEdit.prproj --search-dir /media/raid --lang ar --theme light

# Or use the standalone desktop binary
projmedic-gui MyEdit.prproj --lang ar --theme dark
```

---

### Smart Relink Confidence Scoring

| Signal | Points | Notes |
| --- | --- | --- |
| **Partial BLAKE3 Hash Match** | `+65` | Head 64 KiB + mid 64 KiB + tail 64 KiB + exact length; marks match **Exact** even if renamed. |
| **Exact File Size Match** | `+35` | Combined with filename or hash confirms identity. |
| **Exact Filename** | `+55` | Case-insensitive filename match scores `+50`. |
| **Parent Folder Suffix Match** | `+12` / folder (max `+24`) | Disambiguates duplicate camera card names (`CamA/C0001.MP4` vs `CamB/C0001.MP4`). |
| **Unique Name in Search Scope** | `+15` | Boosts unambiguous filename hits to **High** confidence. |
| **Normalized Stem + Compatible Format** | `+28` + `+12` | Catches proxy/copy variants (`Clip_Proxy.mp4`, `Clip (1).mov`). |

Confidence tiers: **Exact** (`hash match` or `≥ 90`), **High** (`70–89`), **Medium** (`45–69`), **Low** (`< 45`).

---

### Architecture

```text
projmedic/
├── src/
│   ├── core/
│   │   ├── prproj.rs       # Gzip/XML reader, MAX_XML_DEPTH guard, Premiere object graph, XML byte spans
│   │   ├── scanner.rs      # Parallel disk media indexer (walkdir + rayon) & lazy partial hashing
│   │   ├── relink.rs       # Multi-signal relink confidence ranker
│   │   ├── analyzer.rs     # Online/offline checks, 3-tier duplicate detection, unused media, health score
│   │   ├── cache.rs        # OS + project-local + scratch Premiere media cache size analyzer
│   │   ├── repair.rs       # BLAKE3 backup, surgical byte-span XML patcher, atomic write & verification
│   │   ├── hash.rs         # Fast partial BLAKE3 & full streaming BLAKE3 + fingerprint manifests
│   │   ├── sanitize.rs     # BiDi Trojan-Source, ANSI/OSC escape & C0/C1 display sanitizer
│   │   └── path_utils.rs   # Cross-platform Windows/macOS/Linux path normalization, UTF-8 safe redaction
│   ├── report/
│   │   ├── i18n.rs         # Shared English & Arabic string catalog
│   │   ├── html.rs         # Zero-JS strict-CSP offline HTML5 report generator (EN LTR & AR RTL)
│   │   └── markdown.rs     # GitHub-Flavored Markdown report generator (EN & AR)
│   ├── cli/                # Clap CLI subcommands & NO_COLOR-compliant comfy-table terminal output
│   └── gui/                # eframe/egui 0.38 Aegis Native Light/Dark app, Arabic RTL UAX #9 bidi layout, worker
└── tests/
    ├── common/mod.rs       # Realistic PremiereData v3 XML & media/cache fixture builder
    ├── integration_core.rs # Core parser, relink, fingerprint, duplicate, unused, cache, repair & report tests
    ├── integration_cli.rs  # End-to-end compiled CLI binary tests
    └── security_and_ui.rs  # BiDi/ANSI sanitization, MAX_XML_DEPTH, strict-CSP HTML & GUI state tests
```

### Verification & Quality

```bash
cargo fmt --all -- --check
cargo test --all-targets --all-features --locked
cargo test --all-targets --no-default-features --locked
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo clippy --all-targets --no-default-features --locked -- -D warnings
```

Zero `unsafe` code (`#![forbid(unsafe_code)]`) and **0 Clippy warnings** (including `clippy::pedantic`).

---

## <a id="-العربية"></a>العربية

<div dir="rtl">

### نظرة عامة

**ProjMedic** أداة مكتوبة بلغة **Rust** تجمع بين واجهة سطر أوامر فائقة السرعة (**CLI**) وواجهة رسومية نظيفة (**egui GUI**) مع دعم كامل للغة العربية واتجاه **من اليمين إلى اليسار (RTL)**. تتيح الأداة للمونتيرين وفرق ما بعد الإنتاج فحص وإصلاح ملفات مشاريع **أدوبي بريمير برو (`.prproj`)** (سواء كانت مضغوطة بـ Gzip أو XML غير مضغوط) **دون الحاجة إلى فتح برنامج Premiere Pro**، وذلك لاكتشاف الوسائط المفقودة، واقتراح إعادة الربط الذكي، وكشف الملفات المكررة وغير المستخدمة، وقياس حجم ذاكرة الكاش (Media Cache)، وتصدير تقارير HTML وMarkdown وJSON، وإنشاء **نسخة مُصلحة آمنة غير متلفة** مع نسخة احتياطية موثّقة.

### المميزات الرئيسية

| الميزة | التفاصيل |
| --- | --- |
| **اكتشاف الوسائط المفقودة (Offline Media)** | قراءة عناصر `<Media>` مباشرة من ملفات `.prproj` المضغوطة أو غير المضغوطة، ودعم مسارات Windows وmacOS وLinux والمسارات النسبية، مع الاحتفاظ بالمسار الأصلي بدقة واستبعاد العناصر المولّدة تلقائياً (مثل Black Video وColor Matte وAdjustment Layer). |
| **اقتراحات إعادة الربط الذكي (Smart Relink)** | فهرسة متوازية سريعة للمجلدات باستخدام `walkdir` و`rayon`، مع تقييم متعدد الإشارات (**تطابق تام**، **ثقة عالية**، **ثقة متوسطة**، **ثقة منخفضة**) يعتمد على: **البصمة الجزئية BLAKE3** (أول ووسط وآخر 64 كيلوبايت + الحجم بالبايت)، ومطابقة حجم الملف، واسم الملف، ومطابقة أسماء البروكسي، وتشابه المجلدات الأب لتمييز ملفات الكاميرات المتشابهة مثل `CamA/C0001.MP4` مقابل `CamB/C0001.MP4`. |
| **بصمة المشروع (Project Fingerprint)** | إنشاء ملف `.projmedic.json` خفيف للمشروع السليم؛ بحيث لو نُقلت الملفات **وأُعيدت تسميتها لاحقاً** يتم التعرف عليها وإعادة ربطها بنسبة ثقة **100% (تطابق تام)** عبر البصمة الجزئية. |
| **تقرير الوسائط المكررة وغير المستخدمة** | اكتشاف تكرار نفس المسار داخل XML، والملفات المتطابقة في المحتوى على القرص (بالتحقق الكامل عبر BLAKE3 مع حساب المساحة القابلة للاسترداد)، وتشابه أسماء الملفات، واكتشاف الوسائط غير المستخدمة عبر تتبع مخطط المراجع الكامل من كل `Sequence` (بما فيها التسلسلات المتداخلة Nested Sequences). |
| **تقرير حجم ذاكرة التخزين المؤقت (Media Cache)** | فحص آمن (للقراءة فقط) لمجلدات كاش أدوبي القياسية في النظام والمجلدات المحلية بجانب المشروع (`Video Previews` و`Audio Previews` و`Auto-Save`) ومسارات Scratch المستخرجة من XML وأي مجلدات مخصصة، مع تصنيف الملفات (`.cfa`، `.pek`، `.ims`، المعاينات، النسخ التلقائية) وبيان الملفات المرتبطة بالمشروع. |
| **إصلاح آمن غير متلف مع نسخة احتياطية** | **لا يتم تعديل أو استبدال ملف `.prproj` الأصلي أبداً.** يتم أولاً إنشاء نسخة احتياطية مؤرخة والتحقق من تطابقها ببصمة BLAKE3 كاملة، ثم تعديل وسوم المسارات المحددة فقط جراحياً (Byte-span XML patching) للحفاظ على 100% من بيانات أدوبي الأخرى دون تغيير، مع كتابة ذرّية وإعادة قراءة تلقائية للتحقق من سلامة الملف الناتج. |
| **تقارير HTML خالية من JavaScript مع CSP صارم** | تقارير HTML5 مستقلة تماماً تعمل دون إنترنت **بدون أي كود JavaScript** مع سياسة أمان محتوى صارمة (`default-src 'none'; style-src 'unsafe-inline'; img-src data:;`) وتبديل مظهر فاتح/داكن بـ CSS خالص ودعم كامل لاتجاه `dir="rtl"` للعربية، بالإضافة إلى تقارير Markdown وJSON. |
| **واجهة رسومية `egui` (مظهر فاتح وداكن + عربي RTL)** | تصميم **Aegis Native** بالوضع الفاتح والداكن (`--theme light\|dark` أو زر التبديل الفوري)، وتبديل فوري بين **English (LTR)** و**العربية (RTL)**، وانعكاس القائمة الجانبية وصفوف الأدوات تلقائياً، وتشكيل عربي سليم عبر `HarfRust` وخوارزمية الاتجاه المزدوج `UAX #9`، ودعم السحب والإفلات. |

### ضمانات الأمان والتحصين

1. **منع استبدال الملف الأصلي:** يرفض البرنامج أي أمر يحاول الكتابة فوق ملف `.prproj` الأصلي.
2. **نسخة احتياطية موثّقة:** تُنشأ نسخة احتياطية باسم `<project>.backup-YYYYMMDD-HHMMSS.prproj` ويتم التحقق من تطابقها بايت ببايت عبر بصمة **BLAKE3**.
3. **تعديل جراحي لملف XML:** لا يعيد ProjMedic بناء شجرة XML بالكامل، بل يعدل فقط نطاقات البايت الدقيقة لوسوم `<ActualMediaFilePath>` و`<FilePath>` و`<RelativePath>` مع ترميز XML سليم.
4. **التحقق التلقائي بعد الكتابة:** يُعاد فك ضغط وقراءة الملف المُصلح للتأكد من سلامة بنية XML وتطابق كل مسار تم تعديله.
5. **المعاينة التجريبية (`--dry-run`):** يمكنك استعراض جميع التعديلات المقترحة قبل كتابة أي ملف على القرص.
6. **حماية ضد قنابل XML وفك الضغط (`MAX_XML_DEPTH = 2048`):** فرض حد أقصى لحجم XML بعد فك الضغط (512 MiB) وعمق تداخل الوسوم (`2048`) مع تنقيح آمن لمسارات UTF-8 العربية.
7. **تطهير رموز BiDi وANSI والتحكم:** إزالة رموز التلاعب بالاتجاه (Trojan-Source BiDi) وتسلسلات ANSI/OSC ورموز التحكم C0/C1 في العرض والتقارير دون تعديل مسارات نظام الملفات الفعلية.

### التثبيت والبناء

#### عبر Scoop على Windows (موصى به)

</div>

```powershell
scoop bucket add byahmadammar https://github.com/byahmadammar/scoop-bucket
scoop install byahmadammar/projmedic
```

<div dir="rtl">

#### البناء من المصدر (يتطلب Rust 1.95 أو أحدث)

</div>

```bash
# بناء سطر الأوامر (projmedic) والواجهة الرسومية (projmedic-gui)
cargo build --release

# أو بناء سطر الأوامر فقط بدون الواجهة الرسومية
cargo build --release --no-default-features --bin projmedic
```

<div dir="rtl">

### أمثلة سريعة لاستخدام سطر الأوامر (CLI)

</div>

```bash
# 1. فحص مشروع بريمير مع البحث عن الوسائط المفقودة وعرض النتيجة بالعربية
projmedic inspect MyEdit.prproj --search-dir /Volumes/Footage --lang ar

# 2. تصدير تقرير HTML عربي كامل يعمل دون إنترنت (بدون JavaScript وبسياسة CSP صارمة)
projmedic report MyEdit.prproj \
  --search-dir /Volumes/Footage \
  --format html \
  --lang ar \
  --output MyEdit_report_ar.html

# 3. حفظ بصمة المشروع (لإعادة الربط بالبصمة حتى لو تغيّرت أسماء الملفات لاحقاً)
projmedic fingerprint MyEdit.prproj --output MyEdit.projmedic.json

# 4. معاينة الإصلاح أولاً (Dry Run) ثم إنشاء نسخة مُصلحة آمنة مع نسخة احتياطية
projmedic repair MyEdit.prproj -s /Volumes/Footage --dry-run --lang ar
projmedic repair MyEdit.prproj \
  --search-dir /Volumes/Footage \
  --min-confidence high \
  --output MyEdit_repaired.prproj \
  --backup-dir ./backups \
  --report-html ./repair_audit_ar.html \
  --lang ar

# 5. فحص حجم ذاكرة الكاش (Media Cache)
projmedic cache --project MyEdit.prproj --lang ar

# 6. تشغيل الواجهة الرسومية مباشرة بالعربية (RTL) بالوضع الفاتح أو الداكن
projmedic gui MyEdit.prproj --search-dir /Volumes/Footage --lang ar --theme light
projmedic gui MyEdit.prproj --search-dir /Volumes/Footage --lang ar --theme dark
# أو عبر الملف التنفيذي المباشر للواجهة:
projmedic-gui MyEdit.prproj --lang ar --theme dark
```

<div dir="rtl">

### الاختبارات وجودة الكود

</div>

```bash
cargo fmt --all -- --check
cargo test --all-targets --all-features --locked
cargo test --all-targets --no-default-features --locked
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo clippy --all-targets --no-default-features --locked -- -D warnings
```

---

## License

Dual-licensed under [MIT](https://opensource.org/licenses/MIT) or [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0), at your option.
