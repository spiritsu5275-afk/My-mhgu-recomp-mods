use anyhow::{Context, Result};
use mhf_resource::pac;
use mhfz2mhgu::effects::{half, mesh_assets, native, particle_proof};
use mhgu_resource::arc::{self, Asset};
use std::{fs, path::Path};

fn patch_pel_inherit_joint_rotation(pel: &mut [u8]) -> Result<usize> {
    anyhow::ensure!(pel.starts_with(b"PEL\0\x0f\0\0\0"), "unexpected PEL header");
    let mut pos = 8usize;
    let mut patched = 0usize;
    for _group in 0..3 {
        let count = u32::from_le_bytes(pel[pos..pos + 4].try_into()?);
        pos += 4;
        for _ in 0..count {
            let name_len = usize::from(pel[pos]);
            pos += 1 + name_len;
            let script_len = usize::from(pel[pos]);
            pos += 1 + script_len;
            // PEL proof body is 160 bytes; byte 56 is orientation mode:
            // 0 = inherit live joint rotation on every frame (required for 3D sword blade aura!)
            pel[pos + 56] = 0;
            pos += 160;
            patched += 1;
        }
    }
    Ok(patched)
}

fn main() -> Result<()> {
    let dat_dir = Path::new(r"D:\MHF-ZZ-Local\client\dat");
    let gu_w00_arc = Path::new(r"D:\MHGU\data\romfs\nativeNX\arc\player\quest\w00.arc");
    let orig_wh285_arc = Path::new(
        r"C:\Users\Administrator\.gemini\antigravity\brain\322f9ec9-2315-4f56-99c9-172fc54bbbb1\scratch\uploaded_v2\gs_wh285.arc",
    );
    let out_dir = Path::new(r"D:\MHGU\canghui-aura-builder\out");
    fs::create_dir_all(out_dir)?;

    // Namespace MUST be `frontier_<alnum>` (NO second underscore!) so `mhfz-sdk`'s
    // `model.rs` (`effect\frontier_<alnum>\...`) renders all Frontier type-5 mesh particles.
    let namespace = "frontier_wh285";

    // Authentic MHF-ZZ 蒼輝大剣 (Canghui Great Sword Reach-UP Sigil) = effect.bin bank 3013!
    // Verified in mhfo-hd.dll @ 0x126349c & effect.bin bank 3013 (6 weapons x 4 reach tiers):
    //   sel 13: scl=[2.0, 2.5, 2.0] (Short/Med)
    //   sel 14: scl=[2.0, 3.5, 2.0] (Long)
    //   sel 15: scl=[2.0, 5.0, 2.0] (VeryLong — ~376 cm blue flame blade, matches wh285 257.5 cm + ~1.46x tip overhang!)
    //   sel 16: scl=[2.0, 5.7, 2.0] (ExtremeLong — ~428 cm)
    // Each selector emits 5 authentic 3D layers: m363 (cyan plasma core), m365 (RevSub deep cobalt shadow),
    // m364 (scrolling blue blade flames), m366 (3D multi-plane blade aura), m370 (rotating crossguard energy).
    let bank_id: u16 = 3013;
    let selectors: &[u16] = &[13, 14, 15, 16];

    println!("Loading MHF-ZZ effect.bin (bank {bank_id}: 蒼輝大剣)...");
    let bundle = pac::decode(fs::read(dat_dir.join("effect.bin"))?)?;
    let banks = pac::member(&bundle, 18)?;
    let directory = pac::member(&banks, 0)?;
    let bank_count = usize::from(half(&directory, 2)?);
    let slot = directory
        .get(4..)
        .context("short effect index")?
        .chunks_exact(4)
        .take(bank_count)
        .position(|r| r[..2] == 1u16.to_le_bytes() && r[2..] == bank_id.to_le_bytes())
        .with_context(|| format!("missing effect bank {bank_id}"))?;
    let mut clean_bank = pac::member(&banks, slot + 1)?;
    println!("Loaded bank {bank_id} (slot={slot}, {} bytes)", clean_bank.len());

    // Mask out MHF-ZZ def=0xFFFF loop sentinel rows (delay=40) so mhfz2mhgu compiles cleanly
    let em_count = half(&clean_bank, 2)? as usize;
    for row in clean_bank[28..28 + em_count * 112].chunks_exact_mut(112) {
        let def_id = u16::from_le_bytes([row[76], row[77]]);
        if def_id == 0xFFFF {
            row[80] = 0xFF;
            row[81] = 0xFF;
        }
    }

    let gu_bytes = fs::read(gu_w00_arc)?;
    let weapon_entries = arc::entries(&gu_bytes)?;
    let proof = particle_proof(&weapon_entries)?;
    let mut playback = native::Compiler::new(&weapon_entries, proof, namespace)?;

    // Compile each reach tier with native EFL repeat_interval = 40 frames
    // matching bank 3013's exact `def=0xFFFF, delay=40` loop sentinel (20-24 frame seamless overlap!).
    for &sel in selectors {
        playback.configured_bank(
            &clean_bank,
            bank_id,
            sel,
            native::BankOptions {
                native_delay: false,
                absolute_ground: false,
                ceiling_mesh_keys: false,
                stepped_uv_keys: false,
                isolated_uv_tiles: false,
                native_depth_test: false,
                repeat_interval: Some(40),
            },
        )?;
    }

    let pair = pac::member(&bundle, 0)?;
    let fmod_bytes = pac::member(&pair, 0)?;
    let images = pac::member(&bundle, 1)?;
    let mrl = weapon_entries
        .iter()
        .find(|e| e.kind == arc::MATERIAL && e.name == r"effect\base\cm153_000")
        .context("missing GU effect material effect\\base\\cm153_000")?
        .unpack()?;

    let mut bindings = String::from("mesh\tmaterial\ttexture_slot\tatlas\n");
    let aura_mesh_assets = mesh_assets(
        &fmod_bytes,
        &images,
        &mrl,
        &playback,
        namespace,
        false,
        &mut bindings,
    )?;

    println!("Compiled meshes: {:?}", playback.meshes);
    println!("Bindings:\n{bindings}");

    let (mut aura_effects, routes) = playback.finish();
    // Patch proof[56] = 0 on every PEL row so the 3D sword flame blade always inherits live joint orientation!
    for asset in &mut aura_effects {
        if asset.kind == 0x5a525c16 {
            let n = patch_pel_inherit_joint_rotation(&mut asset.data)?;
            println!("Patched PEL {} ({n} rows -> proof[56]=0 live joint rotation)", asset.name);
        }
    }

    println!("Routes (bank {bank_id}):");
    for (idx, chunk) in routes.chunks_exact(4).enumerate() {
        let start = u16::from_le_bytes([chunk[0], chunk[1]]);
        let count = u16::from_le_bytes([chunk[2], chunk[3]]);
        let sel = selectors[idx];
        println!(
            "  route[{idx}] (bank {bank_id} sel {sel}) -> PEL selectors {start}..{} (count={count})",
            start + count
        );
    }

    // Save standalone aura ARC for inspection/reuse
    let mut standalone: Vec<Asset> = Vec::new();
    standalone.extend(aura_mesh_assets);
    standalone.extend(aura_effects);
    fs::write(out_dir.join("canghui_aura_3013.arc"), arc::encode(&standalone)?)?;
    fs::write(out_dir.join("routes.bin"), &routes)?;
    fs::write(out_dir.join("bindings.tsv"), &bindings)?;

    // Merge into original gs_wh285.arc in strict sequential dependency order:
    //   1. original wh285 assets (tex -> mrl -> mod)
    //   2. bank 3013 Canghui blade aura assets (tex -> mrl -> mod -> efl -> pel)
    let orig_bytes = fs::read(orig_wh285_arc)?;
    let orig_entries = arc::entries(&orig_bytes)?;
    let mut merged: Vec<Asset> = Vec::with_capacity(orig_entries.len() + standalone.len());
    for e in &orig_entries {
        merged.push(Asset {
            name: e.name.to_owned(),
            kind: e.kind,
            data: e.unpack()?,
        });
    }
    merged.extend(standalone);

    println!("\nMerged gs_wh285.arc entries ({}):", merged.len());
    for (i, a) in merged.iter().enumerate() {
        println!("  [{i:02}] {} (kind=0x{:08x}, {} B)", a.name, a.kind, a.data.len());
    }

    let encoded = arc::encode(&merged)?;
    fs::write(out_dir.join("gs_wh285.arc"), &encoded)?;
    println!("\nWrote merged gs_wh285.arc: {} bytes", encoded.len());

    // Round-trip & integrity verification
    let verified = arc::entries(&encoded)?;
    assert_eq!(verified.len(), merged.len(), "ARC entry count mismatch");
    let mut efl_count = 0usize;
    let mut pel_count = 0usize;
    for (idx, e) in verified.iter().enumerate() {
        let unpacked = e.unpack().with_context(|| format!("unpack failed at [{idx}] {}", e.name))?;
        assert_eq!(unpacked, merged[idx].data, "data mismatch at [{idx}] {}", e.name);
        if let Some(rest) = e.name.strip_prefix(r"effect\frontier_") {
            let tag_len = rest
                .bytes()
                .take_while(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
                .count();
            assert!(
                tag_len > 0 && rest.as_bytes().get(tag_len) == Some(&b'\\'),
                "path {} violates mhfz-sdk frontier_<alnum>\\ rule!",
                e.name
            );
        }
        if e.kind == 0x6d5ae854 {
            assert!(unpacked.starts_with(b"EFL\0"), "bad EFL magic at {}", e.name);
            efl_count += 1;
        } else if e.kind == 0x5a525c16 {
            assert!(unpacked.starts_with(b"PEL\0"), "bad PEL magic at {}", e.name);
            pel_count += 1;
        }
    }
    println!(
        "VERIFIED: {} entries, {} EFLs, {} PELs, all mhfz-sdk paths valid, all zlib payloads intact.",
        verified.len(),
        efl_count,
        pel_count
    );
    Ok(())
}
