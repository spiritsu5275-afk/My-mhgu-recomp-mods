use anyhow::{Context, Result};
use mhf_resource::pac;
use mhfz2mhgu::effects::{half, mesh_assets, native, particle_proof};
use mhgu_resource::arc::{self, Asset};
use std::{fs, path::Path};

fn main() -> Result<()> {
    let dat_dir = Path::new(r"D:\MHF-ZZ-Local\client\dat");
    let gu_w00_arc = Path::new(r"D:\MHGU\data\romfs\nativeNX\arc\player\quest\w00.arc");
    let out_dir = Path::new(r"D:\MHGU\canghui-aura-builder\out_3013");
    fs::create_dir_all(out_dir)?;

    let namespace = "frontier_wh285";
    // Bank 3013 Great Sword (大剣 蒼輝大剣) 4 reach tiers:
    //   sel 13: scl=[2.0, 2.5, 2.0] (Short/Med)
    //   sel 14: scl=[2.0, 3.5, 2.0] (Long — matches 改歌姬・奏剑 中->长·苍!)
    //   sel 15: scl=[2.0, 5.0, 2.0] (VeryLong)
    //   sel 16: scl=[2.0, 5.7, 2.0] (ExtremeLong)
    let selectors: &[u16] = &[13, 14, 15, 16];

    let bundle = pac::decode(fs::read(dat_dir.join("effect.bin"))?)?;
    let banks = pac::member(&bundle, 18)?;
    let directory = pac::member(&banks, 0)?;
    let bank_count = usize::from(half(&directory, 2)?);
    let bank_id: u16 = 3013;
    let slot = directory[4..]
        .chunks_exact(4)
        .take(bank_count)
        .position(|r| r[..2] == 1u16.to_le_bytes() && r[2..] == bank_id.to_le_bytes())
        .context("missing bank 3013")?;
    let mut clean_bank = pac::member(&banks, slot + 1)?;

    // Mask out def=0xFFFF loop sentinel emitter rows (delay=40)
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
                repeat_interval: Some(40), // exact MHF-ZZ bank 3013 delay=40 loop sentinel!
            },
        )?;
    }

    let pair = pac::member(&bundle, 0)?;
    let fmod_bytes = pac::member(&pair, 0)?;
    let images = pac::member(&bundle, 1)?;
    let mrl = weapon_entries
        .iter()
        .find(|e| e.kind == arc::MATERIAL && e.name == r"effect\base\cm153_000")
        .context("missing GU effect material")?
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
    let (aura_effects, routes) = playback.finish();
    for (idx, chunk) in routes.chunks_exact(4).enumerate() {
        let start = u16::from_le_bytes([chunk[0], chunk[1]]);
        let count = u16::from_le_bytes([chunk[2], chunk[3]]);
        println!(
            "  route[{idx}] (bank 3013 sel {}) -> PEL selectors {start}..{} (count={count})",
            selectors[idx],
            start + count
        );
    }

    let mut standalone: Vec<Asset> = Vec::new();
    standalone.extend(aura_mesh_assets);
    standalone.extend(aura_effects);
    for (i, a) in standalone.iter().enumerate() {
        println!("  [{i:02}] {} (kind=0x{:08x}, {} B)", a.name, a.kind, a.data.len());
    }
    fs::write(out_dir.join("canghui_3013.arc"), arc::encode(&standalone)?)?;
    Ok(())
}
