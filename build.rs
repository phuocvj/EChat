use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn apply_kv(
    line: &str,
    supabase_url: &mut String,
    supabase_anon_key: &mut String,
    github_repo: &mut String,
    room_kdf_domain: &mut String,
) {
    if let Some((k, v)) = line.split_once('=') {
        let key = k.trim();
        let val = v.trim().trim_matches('"').trim_matches('\'');
        if val.is_empty() {
            return;
        }
        match key {
            "supabase_url" => *supabase_url = val.to_string(),
            "supabase_anon_key" => *supabase_anon_key = val.to_string(),
            "github_repo" => *github_repo = val.to_string(),
            "room_kdf_domain" => *room_kdf_domain = val.to_string(),
            _ => {}
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=echat.build.toml");
    println!("cargo:rerun-if-changed=assets/echat-icon.ico");
    println!("cargo:rerun-if-env-changed=ECHAT_BUILD_SUPABASE_URL");
    println!("cargo:rerun-if-env-changed=ECHAT_BUILD_SUPABASE_ANON_KEY");
    println!("cargo:rerun-if-env-changed=ECHAT_BUILD_GITHUB_REPO");
    println!("cargo:rerun-if-env-changed=ECHAT_BUILD_ROOM_KDF_DOMAIN");

    let mut supabase_url = String::new();
    let mut supabase_anon_key = String::new();
    let mut github_repo = String::new();
    let mut room_kdf_domain = String::from("echat-e2ee-v1-room-domain::v1");

    // 1. Optional defaults from Cargo.toml [package.metadata.echat]
    let manifest = fs::read_to_string("Cargo.toml").unwrap_or_default();
    let mut in_section = false;
    for raw_line in manifest.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_section = line == "[package.metadata.echat]";
            continue;
        }
        if in_section {
            apply_kv(
                line,
                &mut supabase_url,
                &mut supabase_anon_key,
                &mut github_repo,
                &mut room_kdf_domain,
            );
        }
    }

    // 2. Local gitignored override file: echat.build.toml
    if let Ok(local_cfg) = fs::read_to_string("echat.build.toml") {
        for raw_line in local_cfg.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
                continue;
            }
            apply_kv(
                line,
                &mut supabase_url,
                &mut supabase_anon_key,
                &mut github_repo,
                &mut room_kdf_domain,
            );
        }
    }

    // 3. CI / environment variable overrides (highest priority)
    if let Ok(v) = env::var("ECHAT_BUILD_SUPABASE_URL") {
        if !v.trim().is_empty() {
            supabase_url = v.trim().to_string();
        }
    }
    if let Ok(v) = env::var("ECHAT_BUILD_SUPABASE_ANON_KEY") {
        if !v.trim().is_empty() {
            supabase_anon_key = v.trim().to_string();
        }
    }
    if let Ok(v) = env::var("ECHAT_BUILD_GITHUB_REPO") {
        if !v.trim().is_empty() {
            github_repo = v.trim().to_string();
        }
    }
    if let Ok(v) = env::var("ECHAT_BUILD_ROOM_KDF_DOMAIN") {
        if !v.trim().is_empty() {
            room_kdf_domain = v.trim().to_string();
        }
    }

    println!("cargo:rustc-env=ECHAT_DEFAULT_SUPABASE_URL={supabase_url}");
    println!("cargo:rustc-env=ECHAT_DEFAULT_SUPABASE_ANON_KEY={supabase_anon_key}");
    println!("cargo:rustc-env=ECHAT_DEFAULT_GITHUB_REPO={github_repo}");
    println!("cargo:rustc-env=ECHAT_ROOM_KDF_DOMAIN={room_kdf_domain}");

    // 4. Embed Windows executable icon directly as a pure-Rust COFF .rsrc object
    // (zero external tools like windres/rc.exe required; works on both GNU/lld and MSVC).
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let ico_path = Path::new("assets/echat-icon.ico");
        if ico_path.exists() {
            if let Ok(out_dir) = env::var("OUT_DIR") {
                let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_else(|_| "x86_64".into());
                let obj_path = PathBuf::from(out_dir).join("echat_icon.res.obj");
                if let Err(err) = build_windows_icon_coff(ico_path, &obj_path, &arch) {
                    println!("cargo:warning=Failed to embed Windows icon: {err}");
                } else {
                    println!("cargo:rustc-link-arg-bin=echat={}", obj_path.display());
                }
            }
        }
    }
}

struct IconEntry {
    width: u8,
    height: u8,
    color_count: u8,
    reserved: u8,
    planes: u16,
    bit_count: u16,
    data: Vec<u8>,
}

fn read_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn read_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn parse_ico(bytes: &[u8]) -> Result<Vec<IconEntry>, String> {
    if bytes.len() < 6 {
        return Err("ICO file too small".into());
    }
    let reserved = read_u16(bytes, 0);
    let ico_type = read_u16(bytes, 2);
    let count = read_u16(bytes, 4) as usize;
    if reserved != 0 || ico_type != 1 || count == 0 {
        return Err("Invalid ICO header".into());
    }
    if bytes.len() < 6 + count * 16 {
        return Err("Truncated ICO directory".into());
    }
    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        let base = 6 + i * 16;
        let size = read_u32(bytes, base + 8) as usize;
        let offset = read_u32(bytes, base + 12) as usize;
        if offset + size > bytes.len() {
            return Err(format!("ICO entry {i} out of bounds"));
        }
        entries.push(IconEntry {
            width: bytes[base],
            height: bytes[base + 1],
            color_count: bytes[base + 2],
            reserved: bytes[base + 3],
            planes: read_u16(bytes, base + 4),
            bit_count: read_u16(bytes, base + 6),
            data: bytes[offset..offset + size].to_vec(),
        });
    }
    Ok(entries)
}

fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_res_dir_header(buf: &mut Vec<u8>, id_entries: u16) {
    push_u32(buf, 0); // Characteristics
    push_u32(buf, 0); // TimeDateStamp
    push_u16(buf, 0); // MajorVersion
    push_u16(buf, 0); // MinorVersion
    push_u16(buf, 0); // NumberOfNamedEntries
    push_u16(buf, id_entries);
}

/// Emits a valid COFF object (`.rsrc$01` + `.rsrc$02`) containing `RT_ICON` (3) and `RT_GROUP_ICON` (14)
/// at resource ID 1 so Windows Explorer, Taskbar, and Win32 `LoadIconW(hInstance, 1)` display our icon.
fn build_windows_icon_coff(ico_path: &Path, out_obj: &Path, arch: &str) -> Result<(), String> {
    let raw = fs::read(ico_path).map_err(|e| e.to_string())?;
    let icons = parse_ico(&raw)?;
    let n = icons.len();

    let (machine, reloc_type): (u16, u16) = match arch {
        "x86_64" => (0x8664, 0x0003),  // IMAGE_FILE_MACHINE_AMD64, IMAGE_REL_AMD64_ADDR32NB
        "x86" => (0x014C, 0x0007),     // IMAGE_FILE_MACHINE_I386, IMAGE_REL_I386_DIR32NB
        "aarch64" => (0xAA64, 0x0002), // IMAGE_FILE_MACHINE_ARM64, IMAGE_REL_ARM64_ADDR32NB
        other => return Err(format!("Unsupported Windows arch for COFF icon: {other}")),
    };

    // Build GRPICONDIR payload (RT_GROUP_ICON ID = 1)
    let mut group_payload = Vec::with_capacity(6 + n * 14);
    push_u16(&mut group_payload, 0);
    push_u16(&mut group_payload, 1);
    push_u16(&mut group_payload, n as u16);
    for (i, icon) in icons.iter().enumerate() {
        group_payload.push(icon.width);
        group_payload.push(icon.height);
        group_payload.push(icon.color_count);
        group_payload.push(icon.reserved);
        push_u16(&mut group_payload, icon.planes.max(1));
        push_u16(&mut group_payload, icon.bit_count);
        push_u32(&mut group_payload, icon.data.len() as u32);
        push_u16(&mut group_payload, (i + 1) as u16);
    }

    // Build `.rsrc$02` (raw 4-byte aligned resource data payloads)
    // Order: icons[0..n] (RT_ICON 1..=n), followed by group_payload (RT_GROUP_ICON 1).
    let mut rsrc02 = Vec::new();
    let mut payload_offsets: Vec<(u32, u32)> = Vec::with_capacity(n + 1);
    for icon in &icons {
        let off = rsrc02.len() as u32;
        rsrc02.extend_from_slice(&icon.data);
        payload_offsets.push((off, icon.data.len() as u32));
        while rsrc02.len() % 4 != 0 {
            rsrc02.push(0);
        }
    }
    let group_off = rsrc02.len() as u32;
    rsrc02.extend_from_slice(&group_payload);
    payload_offsets.push((group_off, group_payload.len() as u32));
    while rsrc02.len() % 4 != 0 {
        rsrc02.push(0);
    }

    // Build `.rsrc$01` (resource directory tree + data entries)
    // Precompute exact section-relative offsets:
    let root_off = 0u32;
    let root_size = 16 + 2 * 8; // 32 bytes (types 3 and 14)

    let type_icon_dir_off = root_off + root_size;
    let type_icon_dir_size = 16 + (n as u32) * 8;

    let type_group_dir_off = type_icon_dir_off + type_icon_dir_size;
    let type_group_dir_size = 16 + 8; // 24 bytes

    let lang_dirs_base = type_group_dir_off + type_group_dir_size;
    let lang_dir_size = 16 + 8; // 24 bytes each, (n + 1) tables

    let data_entries_base = lang_dirs_base + ((n + 1) as u32) * lang_dir_size;
    let data_entry_size = 16u32;

    let mut rsrc01 = Vec::with_capacity((data_entries_base + ((n + 1) as u32) * data_entry_size) as usize);

    // Level 1: Root directory (sorted: 3 = RT_ICON, 14 = RT_GROUP_ICON)
    push_res_dir_header(&mut rsrc01, 2);
    push_u32(&mut rsrc01, 3);
    push_u32(&mut rsrc01, 0x8000_0000 | type_icon_dir_off);
    push_u32(&mut rsrc01, 14);
    push_u32(&mut rsrc01, 0x8000_0000 | type_group_dir_off);

    // Level 2a: RT_ICON name directory (IDs 1..=n)
    push_res_dir_header(&mut rsrc01, n as u16);
    for i in 0..n {
        push_u32(&mut rsrc01, (i + 1) as u32);
        push_u32(&mut rsrc01, 0x8000_0000 | (lang_dirs_base + (i as u32) * lang_dir_size));
    }

    // Level 2b: RT_GROUP_ICON name directory (ID 1)
    push_res_dir_header(&mut rsrc01, 1);
    push_u32(&mut rsrc01, 1);
    push_u32(&mut rsrc01, 0x8000_0000 | (lang_dirs_base + (n as u32) * lang_dir_size));

    // Level 3: Language directories (0x0409 en-US) pointing to IMAGE_RESOURCE_DATA_ENTRY
    for i in 0..=n {
        push_res_dir_header(&mut rsrc01, 1);
        push_u32(&mut rsrc01, 0x0409);
        push_u32(&mut rsrc01, data_entries_base + (i as u32) * data_entry_size);
    }

    // Data entries + relocation records (1 ADDR32NB reloc per data entry)
    // Symbol index i (0..=n) points to payload i inside section 2 (`.rsrc$02`).
    let mut relocs: Vec<(u32, u32)> = Vec::with_capacity(n + 1);
    for (i, &(_payload_off, payload_len)) in payload_offsets.iter().enumerate() {
        let entry_off = rsrc01.len() as u32;
        relocs.push((entry_off, i as u32));
        push_u32(&mut rsrc01, 0); // patched by relocation to RVA of symbol i in .rsrc$02
        push_u32(&mut rsrc01, payload_len);
        push_u32(&mut rsrc01, 0); // CodePage
        push_u32(&mut rsrc01, 0); // Reserved
    }

    // Assemble COFF object:
    // - COFF Header (20 bytes)
    // - 2 Section Headers (2 * 40 = 80 bytes): ".rsrc$01" and ".rsrc$02"
    // - .rsrc$01 raw data
    // - .rsrc$01 relocations ((n + 1) * 10 bytes)
    // - .rsrc$02 raw data
    // - Symbol Table ((n + 1) * 18 bytes) + String Table (4 bytes = 0x04000000)
    let rsrc01_raw_ptr = 20u32 + 2 * 40;
    let rsrc01_reloc_ptr = rsrc01_raw_ptr + rsrc01.len() as u32;
    let rsrc02_raw_ptr = rsrc01_reloc_ptr + ((relocs.len() as u32) * 10);
    let sym_table_ptr = rsrc02_raw_ptr + rsrc02.len() as u32;
    let num_symbols = payload_offsets.len() as u32;

    let mut obj = Vec::with_capacity(sym_table_ptr as usize + (num_symbols as usize) * 18 + 4);

    // COFF File Header (20 bytes)
    push_u16(&mut obj, machine);
    push_u16(&mut obj, 2); // NumberOfSections
    push_u32(&mut obj, 0); // TimeDateStamp
    push_u32(&mut obj, sym_table_ptr);
    push_u32(&mut obj, num_symbols);
    push_u16(&mut obj, 0); // SizeOfOptionalHeader
    push_u16(&mut obj, 0); // Characteristics

    // Section Header 1: ".rsrc$01" (40 bytes)
    obj.extend_from_slice(b".rsrc$01");
    push_u32(&mut obj, 0); // VirtualSize
    push_u32(&mut obj, 0); // VirtualAddress
    push_u32(&mut obj, rsrc01.len() as u32);
    push_u32(&mut obj, rsrc01_raw_ptr);
    push_u32(&mut obj, rsrc01_reloc_ptr);
    push_u32(&mut obj, 0); // PointerToLinenumbers
    push_u16(&mut obj, relocs.len() as u16);
    push_u16(&mut obj, 0); // NumberOfLinenumbers
    push_u32(&mut obj, 0x4000_0040); // IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_READ

    // Section Header 2: ".rsrc$02" (40 bytes)
    obj.extend_from_slice(b".rsrc$02");
    push_u32(&mut obj, 0);
    push_u32(&mut obj, 0);
    push_u32(&mut obj, rsrc02.len() as u32);
    push_u32(&mut obj, rsrc02_raw_ptr);
    push_u32(&mut obj, 0);
    push_u32(&mut obj, 0);
    push_u16(&mut obj, 0);
    push_u16(&mut obj, 0);
    push_u32(&mut obj, 0x4000_0040);

    // Section 1 data
    obj.extend_from_slice(&rsrc01);

    // Section 1 relocations (10 bytes each)
    for &(vaddr, sym_idx) in &relocs {
        push_u32(&mut obj, vaddr);
        push_u32(&mut obj, sym_idx);
        push_u16(&mut obj, reloc_type);
    }

    // Section 2 data
    obj.extend_from_slice(&rsrc02);

    // Symbol Table: one static symbol `$R000000`, `$R000001`, ... per payload in Section 2
    for (i, &(payload_off, _)) in payload_offsets.iter().enumerate() {
        let name = format!("$R{:06X}", i);
        obj.extend_from_slice(&name.as_bytes()[..8]);
        push_u32(&mut obj, payload_off);
        push_u16(&mut obj, 2); // SectionNumber = 2 (`.rsrc$02`, 1-based)
        push_u16(&mut obj, 0); // Type
        obj.push(3); // StorageClass = IMAGE_SYM_CLASS_STATIC
        obj.push(0); // NumberOfAuxSymbols
    }

    // Empty String Table (4-byte size = 4)
    push_u32(&mut obj, 4);

    fs::write(out_obj, &obj).map_err(|e| e.to_string())?;
    Ok(())
}
