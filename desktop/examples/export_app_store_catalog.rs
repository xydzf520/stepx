//! Export the desktop Rust `curated_catalog()` as a compact Android raw-resource JSON array.
//!
//! Usage:
//!   cargo run --example export_app_store_catalog -- [--output companion-app/res/raw/app_store_catalog.json]
//!
//! The exporter intentionally does not depend on Android or desktop build scripts. It uses the
//! canonical Rust catalog as input, selects each app's active offer, keeps only safe HTTPS direct
//! APK download links, and stable-sorts featured entries before the remaining curated rank order.
//! Pass `--include-store-pages` only for diagnostics; the generated Android resource defaults to
//! direct artifact links because a standalone client cannot install an HTML store detail page.

use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use std::{
    collections::HashSet,
    env, fs,
    net::{Ipv4Addr, Ipv6Addr},
    path::PathBuf,
};
use stepx_companion::app_store::{
    curated_catalog, StoreApp, StoreCategory, StoreSource, StoreSourceOffer,
};
use url::{Host, Url};

const DEFAULT_OUTPUT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/companion-app/res/raw/app_store_catalog.json"
);
const MAX_COMPACT_RESOURCE_BYTES: usize = 768 * 1024;
const MAX_URL_BYTES: usize = 2048;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CompactCatalogEntry {
    package: String,
    name: String,
    developer: String,
    category: String,
    category_label: String,
    tagline: String,
    description: String,
    icon_url: String,
    rating: Option<f32>,
    download_count_label: String,
    featured: bool,
    version_name: String,
    version_code: u64,
    size_bytes: u64,
    download_url: String,
    source: String,
    updated_at: String,
    md5: String,
    changelog: String,
}

#[derive(Debug, Default)]
struct ExportOptions {
    output: Option<PathBuf>,
    include_store_pages: bool,
}

#[derive(Debug, Default)]
struct ExportStats {
    input_count: usize,
    exported_count: usize,
    featured_count: usize,
    skipped_no_offer: usize,
    skipped_unsafe_url: usize,
    skipped_non_direct_url: usize,
    skipped_bad_metadata: usize,
}

fn print_usage() {
    println!(
        "Usage: cargo run --example export_app_store_catalog -- [--output <app_store_catalog.json>] [--include-store-pages]\n\
         Default output: {DEFAULT_OUTPUT}\n\
         Default mode keeps only direct APK artifact URLs; --include-store-pages is diagnostic."
    );
}

fn parse_args() -> Result<ExportOptions> {
    let mut options = ExportOptions::default();
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                print_usage();
                std::process::exit(0);
            }
            "--include-store-pages" => {
                options.include_store_pages = true;
            }
            "--output" => {
                let value = args.next().context("--output requires a filesystem path")?;
                if options.output.replace(PathBuf::from(value)).is_some() {
                    bail!("--output may only be supplied once");
                }
            }
            _ if arg.starts_with('-') => bail!("unknown option: {arg}"),
            _ => {
                if options.output.replace(PathBuf::from(arg)).is_some() {
                    bail!("output path may only be supplied once");
                }
            }
        }
    }
    Ok(options)
}

/// Exact serde representation of the unit variants in `StoreCategory`.
fn category_key(category: StoreCategory) -> &'static str {
    match category {
        StoreCategory::All => "All",
        StoreCategory::Social => "Social",
        StoreCategory::Media => "Media",
        StoreCategory::Productivity => "Productivity",
        StoreCategory::Tools => "Tools",
        StoreCategory::Lifestyle => "Lifestyle",
        StoreCategory::Updatable => "Updatable",
        StoreCategory::Installed => "Installed",
    }
}

/// Exact serde representation of the unit variants in `StoreSource`.
fn source_key(source: StoreSource) -> &'static str {
    match source {
        StoreSource::Tencent => "Tencent",
        StoreSource::Huawei => "Huawei",
        StoreSource::Official => "Official",
        StoreSource::Global => "Global",
        StoreSource::StepOs => "StepOs",
        StoreSource::GitHub => "GitHub",
        StoreSource::FDroid => "FDroid",
    }
}

fn has_dangerous_control_chars(value: &str) -> bool {
    value
        .chars()
        .any(|ch| ch == '\0' || (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')))
}

fn is_plausible_android_package(package: &str) -> bool {
    let mut parts = package.split('.');
    let mut part_count = 0usize;
    for part in &mut parts {
        part_count += 1;
        let mut chars = part.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        if !(first.is_ascii_alphabetic() || first == '_')
            || !chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        {
            return false;
        }
    }
    part_count >= 2
}

fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_multicast()
        // Carrier-grade NAT shared address space, 100.64.0.0/10.
        || (octets[0] == 100 && (64..=127).contains(&octets[1]))
        // Reserved/protocol assignments which are not normal public web hosts.
        || octets[0] >= 240)
}

fn is_public_ipv6(ip: Ipv6Addr) -> bool {
    if ip.is_unspecified() || ip.is_loopback() || ip.is_multicast() {
        return false;
    }
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_ipv4(v4);
    }
    let segments = ip.segments();
    // fc00::/7 unique-local and fe80::/10 link-local are not Internet routable.
    if segments[0] & 0xfe00 == 0xfc00 || segments[0] & 0xffc0 == 0xfe80 {
        return false;
    }
    // 2001:db8::/32 is documentation-only address space.
    !(segments[0] == 0x2001 && segments[1] == 0x0db8)
}

fn is_public_domain(domain: &str) -> bool {
    let domain = domain.trim_end_matches('.').to_ascii_lowercase();
    !domain.is_empty()
        // A bundled catalog must not depend on single-label intranet hostnames.
        && domain.contains('.')
        && domain != "localhost"
        && !domain.ends_with(".localhost")
        && !domain.ends_with(".local")
        && !domain.ends_with(".lan")
        && !domain.ends_with(".internal")
        && !domain.ends_with(".arpa")
        && !domain.ends_with(".onion")
        && !domain.ends_with(".test")
        && !domain.ends_with(".example")
        && !domain.ends_with(".invalid")
}

/// Conservative URL hygiene for an APK link bundled into a mobile client.
///
/// This does not attempt reputation scoring. It rejects malformed links, non-HTTPS schemes,
/// whitespace/control characters, credentials in userinfo, missing hosts, localhost-like names,
/// and non-public IP literals.
fn is_safe_https_download_url(raw: &str) -> bool {
    if raw.is_empty()
        || raw.len() > MAX_URL_BYTES
        || raw.trim() != raw
        || raw.chars().any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return false;
    }
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    match url.host() {
        Some(Host::Domain(domain)) => is_public_domain(&domain),
        Some(Host::Ipv4(ip)) => is_public_ipv4(ip),
        Some(Host::Ipv6(ip)) => is_public_ipv6(ip),
        None => false,
    }
}

/// Mirrors the desktop catalog's weak-link rules: these are HTML store/detail/interstitial pages,
/// not artifact URLs that a standalone Android client can download and install directly.
fn is_indirect_store_page(raw: &str) -> bool {
    raw.contains("sj.qq.com/appdetail")
        || raw.contains("appgallery.huawei.com/app/")
        || (raw.contains("f-droid.org") && raw.contains("/packages/"))
        || raw.contains("sjy.00008")
        || raw.contains("sjy.00009")
}

fn is_direct_apk_download_url(raw: &str) -> bool {
    if !is_safe_https_download_url(raw) || is_indirect_store_page(raw) {
        return false;
    }
    // APkpure's direct artifact endpoint does not use an `.apk` path suffix, but the desktop
    // merger already treats it as a direct APK URL.
    if raw.contains("d.apkpure.com/b/APK/") {
        return true;
    }
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    url.path().to_ascii_lowercase().ends_with(".apk")
}

fn metadata_is_safe(app: &StoreApp) -> bool {
    !app.package.trim().is_empty()
        && app.package.trim() == app.package
        && is_plausible_android_package(&app.package)
        && !app.name.trim().is_empty()
        && !has_dangerous_control_chars(&app.package)
        && !has_dangerous_control_chars(&app.name)
        && !has_dangerous_control_chars(&app.developer)
        && !has_dangerous_control_chars(&app.tagline)
        && !has_dangerous_control_chars(&app.description)
        && !has_dangerous_control_chars(&app.icon_url)
        && !has_dangerous_control_chars(&app.changelog)
}

fn offer_metadata_is_safe(offer: &StoreSourceOffer) -> bool {
    !has_dangerous_control_chars(&offer.version_name)
        && !has_dangerous_control_chars(&offer.updated_at)
        && !has_dangerous_control_chars(&offer.md5)
        && !has_dangerous_control_chars(&offer.changelog)
}

fn compact_entry(app: &StoreApp, offer: &StoreSourceOffer) -> CompactCatalogEntry {
    let category_label = if app.category_label.trim().is_empty() {
        app.category.label().to_string()
    } else {
        app.category_label.clone()
    };
    let version_name = if offer.version_name.trim().is_empty() {
        "最新版".to_string()
    } else {
        offer.version_name.clone()
    };
    // StoreApp::changelog is the user-facing release note used by desktop details. Offer-level
    // changelog is often only a source/channel annotation, so it is only a fallback here.
    let changelog = if app.changelog.trim().is_empty() {
        offer.changelog.clone()
    } else {
        app.changelog.clone()
    };

    CompactCatalogEntry {
        package: app.package.clone(),
        name: app.name.clone(),
        developer: app.developer.clone(),
        category: category_key(app.category).to_string(),
        category_label,
        tagline: app.tagline.clone(),
        description: app.description.clone(),
        icon_url: app.icon_url.clone(),
        rating: app.rating,
        download_count_label: app.download_count_label.clone(),
        featured: app.featured,
        version_name,
        version_code: offer.version_code,
        size_bytes: offer.size_bytes,
        download_url: offer.download_url.clone(),
        source: source_key(offer.source).to_string(),
        updated_at: offer.updated_at.clone(),
        md5: offer.md5.clone(),
        changelog,
    }
}

fn validate_entries(
    entries: &[CompactCatalogEntry],
    serialized_len: usize,
    require_direct_apk: bool,
) -> Result<()> {
    ensure!(!entries.is_empty(), "curated catalog export is empty");
    ensure!(
        serialized_len <= MAX_COMPACT_RESOURCE_BYTES,
        "compact catalog is {serialized_len} bytes, exceeding Android raw-resource budget {MAX_COMPACT_RESOURCE_BYTES}"
    );

    let mut packages = HashSet::with_capacity(entries.len());
    let mut seen_non_featured = false;
    for (index, entry) in entries.iter().enumerate() {
        ensure!(
            packages.insert(entry.package.as_str()),
            "duplicate package in export: {}",
            entry.package
        );
        ensure!(
            is_safe_https_download_url(&entry.download_url),
            "unsafe or non-HTTPS download URL survived filtering at row {index}: {}",
            entry.package
        );
        ensure!(
            !require_direct_apk || is_direct_apk_download_url(&entry.download_url),
            "non-direct download URL survived filtering at row {index}: {}",
            entry.package
        );
        for (field, value) in [
            ("package", entry.package.as_str()),
            ("name", entry.name.as_str()),
            ("developer", entry.developer.as_str()),
            ("category", entry.category.as_str()),
            ("categoryLabel", entry.category_label.as_str()),
            ("tagline", entry.tagline.as_str()),
            ("description", entry.description.as_str()),
            ("iconUrl", entry.icon_url.as_str()),
            ("downloadCountLabel", entry.download_count_label.as_str()),
            ("versionName", entry.version_name.as_str()),
            ("downloadUrl", entry.download_url.as_str()),
            ("source", entry.source.as_str()),
            ("updatedAt", entry.updated_at.as_str()),
        ] {
            ensure!(
                !value.trim().is_empty(),
                "required field {field} is empty for {}",
                entry.package
            );
        }
        ensure!(
            entry.rating.is_some(),
            "rating is missing for {}",
            entry.package
        );
        if entry.featured {
            ensure!(
                !seen_non_featured,
                "featured entry {} appears after a non-featured entry",
                entry.package
            );
        } else {
            seen_non_featured = true;
        }
    }
    Ok(())
}

fn export_catalog(output: &PathBuf, include_store_pages: bool) -> Result<ExportStats> {
    let catalog = curated_catalog();
    let mut stats = ExportStats {
        input_count: catalog.len(),
        ..ExportStats::default()
    };
    let mut ranked_entries = Vec::with_capacity(catalog.len());

    for (rank, app) in catalog.iter().enumerate() {
        if !metadata_is_safe(app) {
            stats.skipped_bad_metadata += 1;
            continue;
        }
        let Some(offer) = app.active_offer() else {
            stats.skipped_no_offer += 1;
            continue;
        };
        if !offer_metadata_is_safe(offer) {
            stats.skipped_bad_metadata += 1;
            continue;
        }
        if !is_safe_https_download_url(&offer.download_url) {
            stats.skipped_unsafe_url += 1;
            continue;
        }
        if !include_store_pages && !is_direct_apk_download_url(&offer.download_url) {
            stats.skipped_non_direct_url += 1;
            continue;
        }
        ranked_entries.push((rank, compact_entry(app, offer)));
    }

    // Rust slice::sort_by is stable. The explicit rank tie-breaker documents that ordering is
    // featured first, then the original curated catalog rank within each group.
    ranked_entries.sort_by(|(rank_a, entry_a), (rank_b, entry_b)| {
        entry_b
            .featured
            .cmp(&entry_a.featured)
            .then_with(|| rank_a.cmp(rank_b))
    });
    let entries: Vec<CompactCatalogEntry> =
        ranked_entries.into_iter().map(|(_, entry)| entry).collect();

    stats.exported_count = entries.len();
    stats.featured_count = entries.iter().filter(|entry| entry.featured).count();

    let mut json = serde_json::to_string(&entries).context("serialize compact app catalog")?;
    json.push('\n');
    validate_entries(&entries, json.len(), !include_store_pages)?;

    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("create output directory {}", parent.display()))?;
    }
    fs::write(output, json.as_bytes())
        .with_context(|| format!("write compact app catalog to {}", output.display()))?;
    Ok(stats)
}

fn main() -> Result<()> {
    let options = parse_args()?;
    let output = options
        .output
        .unwrap_or_else(|| PathBuf::from(DEFAULT_OUTPUT));
    let stats = export_catalog(&output, options.include_store_pages)?;
    println!(
        "exported {} / {} curated apps ({} featured) to {}",
        stats.exported_count,
        stats.input_count,
        stats.featured_count,
        output.display()
    );
    println!(
        "skipped: no active offer={}, unsafe/non-HTTPS URL={}, non-direct store/page URL={}, unsafe metadata={}",
        stats.skipped_no_offer,
        stats.skipped_unsafe_url,
        stats.skipped_non_direct_url,
        stats.skipped_bad_metadata
    );
    println!(
        "mode: {}; compact JSON size: {} bytes (budget: {} bytes)",
        if options.include_store_pages {
            "diagnostic HTTPS store pages included"
        } else {
            "direct APK artifact URLs only"
        },
        fs::metadata(&output).map(|m| m.len()).unwrap_or(0),
        MAX_COMPACT_RESOURCE_BYTES
    );
    Ok(())
}
