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
            // PEL proof body is 160 bytes; byte 56 = orientation mode:
            // 0 = inherit live joint rotation on every frame (required for 3D weapon blade aura!)
            pel[pos + 56] = 0;
            pos += 160;
            patched += 1;
        }
    }
    Ok(patched)
}

fn load_bank(banks: &[u8], directory: &[u8], bank_count: usize, bank_id: u16) -> Result<(Vec<u8>, Vec<u8>)> {
    let slot = directory
        .get(4..)
        .context("short effect index")?
        .chunks_exact(4)
        .take(bank_count)
        .position(|r| r[..2] == 1u16.to_le_bytes() && r[2..] == bank_id.to_le_bytes())
        .with_context(|| format!("missing effect bank {bank_id}"))?;
    let raw = pac::member(banks, slot + 1)?;
    let mut clean = raw.clone();
    let em_count = half(&clean, 2)? as usize;
    for row in clean[28..28 + em_count * 112].chunks_exact_mut(112) {
        if u16::from_le_bytes([row[76], row[77]]) == 0xFFFF {
            row[80] = 0xFF;
            row[81] = 0xFF;
        }
    }
    Ok((raw, clean))
}

fn main() -> Result<()> {
    let dat_dir = Path::new(r"D:\MHF-ZZ-Local\client\dat");
    let gu_w00_arc = Path::new(r"D:\MHGU\data\romfs\nativeNX\arc\player\quest\w00.arc");
    let out_dir = Path::new(r"D:\MHGU\wh133_blue_aura_devkit");
    let compiled_dir = out_dir.join("compiled_mhgu_aura");
    let src_dir = out_dir.join("source_mhfzz");
    fs::create_dir_all(&compiled_dir)?;
    fs::create_dir_all(&src_dir)?;

    // Namespace MUST be `frontier_<alnum>` (NO second underscore!) so `mhfz-sdk`'s
    // `model.rs` renders all Frontier type-5 mesh particles.
    let namespace = "frontier_wh133";

    let bundle = pac::decode(fs::read(dat_dir.join("effect.bin"))?)?;
    let banks = pac::member(&bundle, 18)?;
    let directory = pac::member(&banks, 0)?;
    let bank_count = usize::from(half(&directory, 2)?);

    let (raw_4027, bank_4027) = load_bank(&banks, &directory, bank_count, 4027)?;
    let (raw_3013, bank_3013) = load_bank(&banks, &directory, bank_count, 3013)?;
    fs::write(src_dir.join("bank_4027.bin"), &raw_4027)?;
    fs::write(src_dir.join("bank_3013.bin"), &raw_3013)?;

    let gu_bytes = fs::read(gu_w00_arc)?;
    let weapon_entries = arc::entries(&gu_bytes)?;
    let proof = particle_proof(&weapon_entries)?;
    let mut playback = native::Compiler::new(&weapon_entries, proof, namespace)?;

    // 6 presets compiled into one PEL (`effect\frontier_wh133\particles`):
    let plan: &[(&[u8], u16, u16, u32, &str)] = &[
        (&bank_4027, 4027, 32, 60, "GL Ice Blade (4027:32) - 冰青羽状刃光(主推)"),
        (&bank_4027, 4027, 31, 60, "GL Water Blade (4027:31) - 水蓝羽状刃光"),
        (&bank_4027, 4027, 33, 60, "GL Sky-Blue Blade (4027:33) - 淡天蓝羽状刃光"),
        (&bank_3013, 3013,  4, 40, "Canghui Lance 225cm (3013:4) - 5层3D苍辉枪(贴合)"),
        (&bank_3013, 3013,  5, 40, "Canghui Lance 338cm (3013:5) - 5层3D苍辉枪(长刃)"),
        (&bank_3013, 3013, 14, 40, "Canghui GS 263cm (3013:14) - 5层3D苍辉宽刃"),
    ];

    for &(bank_data, bank_id, sel, repeat, _label) in plan {
        playback.configured_bank(
            bank_data,
            bank_id,
            sel,
            native::BankOptions {
                native_delay: false,
                absolute_ground: false,
                ceiling_mesh_keys: false,
                stepped_uv_keys: false,
                isolated_uv_tiles: false,
                native_depth_test: false,
                repeat_interval: Some(repeat),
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

    let (mut aura_effects, routes) = playback.finish();
    for asset in &mut aura_effects {
        if asset.kind == 0x5a525c16 {
            let n = patch_pel_inherit_joint_rotation(&mut asset.data)?;
            println!("Patched PEL {} ({n} rows -> proof[56]=0 live joint rotation)", asset.name);
        }
    }

    let mut route_report = String::new();
    println!("\n=== PRESET SELECTORS ===");
    for (idx, chunk) in routes.chunks_exact(4).enumerate() {
        let start = u16::from_le_bytes([chunk[0], chunk[1]]);
        let count = u16::from_le_bytes([chunk[2], chunk[3]]);
        let list: Vec<u16> = (start..start + count).collect();
        let line = format!("route[{idx}] {:48} -> selectors: {:?}\n", plan[idx].4, list);
        print!("{line}");
        route_report.push_str(&line);
    }

    let mut standalone: Vec<Asset> = Vec::with_capacity(aura_mesh_assets.len() + aura_effects.len());
    standalone.extend(aura_mesh_assets);
    standalone.extend(aura_effects);

    let encoded = arc::encode(&standalone)?;
    fs::write(compiled_dir.join("wh133_blue_aura.arc"), &encoded)?;
    fs::write(compiled_dir.join("routes.bin"), &routes)?;
    fs::write(compiled_dir.join("routes_summary.txt"), &route_report)?;
    fs::write(compiled_dir.join("bindings.tsv"), &bindings)?;

    // Verify ARC integrity & namespace rule
    let verified = arc::entries(&encoded)?;
    assert_eq!(verified.len(), standalone.len());
    let mut efl_count = 0usize;
    let mut pel_count = 0usize;
    for (idx, e) in verified.iter().enumerate() {
        let unpacked = e.unpack()?;
        assert_eq!(unpacked, standalone[idx].data);
        if let Some(rest) = e.name.strip_prefix(r"effect\frontier_") {
            let n = rest
                .bytes()
                .take_while(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
                .count();
            assert!(
                n > 0 && rest.as_bytes().get(n) == Some(&b'\\'),
                "path {} violates mhfz-sdk frontier_<alnum>\\ rule!",
                e.name
            );
        }
        if e.kind == 0x6d5ae854 {
            assert!(unpacked.starts_with(b"EFL\0"));
            efl_count += 1;
        } else if e.kind == 0x5a525c16 {
            assert!(unpacked.starts_with(b"PEL\0"));
            pel_count += 1;
        }
    }
    println!(
        "\nVERIFIED: wh133_blue_aura.arc -> {} entries, {} EFLs, {} PELs, {} bytes.",
        verified.len(),
        efl_count,
        pel_count,
        encoded.len()
    );
    Ok(())
}
