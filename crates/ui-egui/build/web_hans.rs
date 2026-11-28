//! Build the browser interface's Simplified Chinese fallback from the pinned craft-fonts and
//! craft-i18n inputs. It is a separate UI asset, outside the document font registry.

use std::error::Error;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use skera::{Plan, SubsetFlags, subset_font};
use skrifa::raw::collections::IntSet;
use skrifa::raw::types::NameId;
use skrifa::{FontRef, GlyphId, Tag};

const FAMILY_DIR: &str = "fonts/lxgw-wenkai-lite";
const SOURCE: &str = "LXGWWenKaiLite-Regular.ttf";
// Match the release-pinned inputs recorded in ATTRIBUTION.toml.
const SOURCE_SHA256: &str = "f799a538a3355877e597a0ae04050e897932c9ae7689eb9227c2953c5dd549ea";
const OFL_SHA256: &str = "0333a85fe077b6849f8e417acc44e8bd879442ceb681e271acf93e2d57fd4e2e";
// Keep the existing 4 MiB browser cap for non-Japanese CJK faces.
const MAX_BYTES: usize = 4 << 20;

pub fn write(output: &Path) -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-env-changed=CRAFT_FONTS_DIR");
    println!("cargo::rerun-if-env-changed=CRAFT_FONTS_REQUIRED");
    // The catalog build already watches the craft-i18n environment.
    let fonts = std::env::var_os("CRAFT_FONTS_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from);
    let catalogs = std::env::var_os("CRAFT_I18N_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from);
    let mut bytes = Vec::new();
    if let (Some(fonts), Some(catalogs)) = (fonts, catalogs) {
        match subset(&fonts, &catalogs) {
            Ok(font) => bytes = font,
            Err(error) if std::env::var_os("CRAFT_FONTS_REQUIRED").is_some() => return Err(error),
            Err(error) => println!("cargo::warning=skipping the optional browser Simplified Chinese UI fallback: {error}"),
        }
    }
    std::fs::write(output, bytes)?;
    Ok(())
}

fn subset(fonts: &Path, catalogs: &Path) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut unicodes = IntSet::<u32>::empty();
    for name in ["common.tsv", "pdfcraft.tsv"] {
        let path = catalogs.join("locales/zh-hans").join(name);
        println!("cargo::rerun-if-changed={}", path.display());
        let catalog = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        // TSV escapes are ASCII. The third column gives the translated characters directly.
        let translations = catalog.lines().filter(|line| !line.starts_with('#')).filter_map(|line| line.split('\t').nth(2));
        unicodes.extend(translations.flat_map(str::chars).filter(|c| !c.is_ascii()).map(u32::from));
    }
    if unicodes.is_empty() {
        return Err("the Simplified Chinese catalogs contain no translated glyphs".into());
    }

    // The pinned craft-fonts manifest used by Embed::subset_to has no LXGW UI entry.
    // Use the same Fontations subsetter on the separately attributed face.
    let family = fonts.join(FAMILY_DIR);
    read_pinned(&family.join("OFL.txt"), OFL_SHA256, 16 << 10)?;
    let bytes = read_pinned(&family.join(SOURCE), SOURCE_SHA256, 16 << 20)?;
    let font = FontRef::new(&bytes)?;
    // Keep the original copyright and licence entries with the rest of the face's names.
    let plan = Plan::new(
        &IntSet::<GlyphId>::empty(),
        &unicodes,
        &font,
        SubsetFlags::default(),
        &IntSet::<Tag>::empty(),
        &IntSet::<Tag>::all(),
        &IntSet::<Tag>::all(),
        &IntSet::<NameId>::all(),
        &IntSet::<u16>::all(),
    );
    let subset = subset_font(&font, &plan).map_err(|e| format!("{SOURCE}: {e}"))?;
    if subset.len() > MAX_BYTES {
        return Err(format!("the browser Simplified Chinese font exceeds the {MAX_BYTES}-byte limit ({} bytes)", subset.len()).into());
    }
    Ok(subset)
}

fn read_pinned(path: &Path, sha256: &str, max_bytes: u64) -> Result<Vec<u8>, Box<dyn Error>> {
    println!("cargo::rerun-if-changed={}", path.display());
    let mut bytes = Vec::new();
    std::fs::File::open(path).and_then(|file| file.take(max_bytes + 1).read_to_end(&mut bytes)).map_err(|e| format!("{}: {e}", path.display()))?;
    let digest: String = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    if digest != sha256 {
        return Err(format!("{}: SHA-256 differs from the release-pinned craft-fonts input", path.display()).into());
    }
    Ok(bytes)
}
