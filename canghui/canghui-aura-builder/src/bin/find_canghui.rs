use anyhow::Result;
use mhf_resource::pac;
use mhfz2mhgu::effects::half;
use std::{fs, path::Path};

fn main() -> Result<()> {
    let dat_dir = Path::new(r"D:\MHF-ZZ-Local\client\dat");

    // 1. Decode mhfpac.bin and search for Shift-JIS "蒼輝" (0x91 0x93 0x8b 0x50)
    println!("=== 1. Searching mhfpac.bin for 蒼輝 ===");
    let mhfpac = pac::decode(fs::read(dat_dir.join("mhfpac.bin"))?)?;
    let pat = [0x91u8, 0x93, 0x8b, 0x50]; // 蒼輝
    let mut pos = 0;
    let mut hits = 0;
    while let Some(rel) = mhfpac[pos..].windows(4).position(|w| w == pat) {
        let at = pos + rel;
        let mut s = at;
        while s > 0 && mhfpac[s - 1] != 0 { s -= 1; }
        let mut e = at;
        while e < mhfpac.len() && mhfpac[e] != 0 { e += 1; }
        println!("  mhfpac @ 0x{s:06x}..0x{e:06x} (len={}) hex={:02x?}", e - s, &mhfpac[s..e]);
        // Also find pointer to `s` in mhfpac!
        let ptr_bytes = (s as u32).to_le_bytes();
        let mut ppos = 0;
        let mut phits = 0;
        while let Some(prel) = mhfpac[ppos..].windows(4).position(|w| w == ptr_bytes) {
            let pat_at = ppos + prel;
            println!("    ptr ref @ 0x{pat_at:06x} (idx in table?)");
            ppos = pat_at + 4;
            phits += 1;
            if phits >= 4 { break; }
        }
        pos = e + 1;
        hits += 1;
        if hits >= 20 { break; }
    }

    // 2. Scan ALL banks in effect.bin for blue/cyan weapon auras or blade meshes
    println!("\n=== 2. Scanning ALL banks in effect.bin for blue/cyan or blade-like auras ===");
    let bundle = pac::decode(fs::read(dat_dir.join("effect.bin"))?)?;
    let banks = pac::member(&bundle, 18)?;
    let directory = pac::member(&banks, 0)?;
    let bank_count = usize::from(half(&directory, 2)?);
    println!("Total banks in effect.bin: {bank_count}");
    for slot in 0..bank_count {
        let rec = &directory[4 + slot * 4..4 + slot * 4 + 4];
        let kind = u16::from_le_bytes([rec[0], rec[1]]);
        let bank_id = u16::from_le_bytes([rec[2], rec[3]]);
        if kind != 1 { continue; }
        let Ok(data) = pac::member(&banks, slot + 1) else { continue };
        if data.len() < 28 || half(&data, 0).unwrap_or(0) < 4 { continue; }
        let counts: [usize; 6] = [
            half(&data, 2)? as usize,
            half(&data, 4)? as usize,
            half(&data, 6)? as usize,
            half(&data, 8)? as usize,
            half(&data, 10)? as usize,
            half(&data, 12)? as usize,
        ];
        let mut tail = &data[28..];
        let strides = [112, 24, 16, 16, 56, 140];
        let mut tables = [&[][..]; 6];
        let mut ok = true;
        for i in 0..6 {
            if let Some((t, rest)) = tail.split_at_checked(counts[i] * strides[i]) {
                tables[i] = t;
                tail = rest;
            } else {
                ok = false;
                break;
            }
        }
        if !ok { continue; }
        let [emitters, _vectors, colors, _mkeys, short_defs, _wide_defs] = tables;

        // Collect blue/cyan color keys (B >= 160 && B > R + 40)
        let mut blue_cks = std::collections::BTreeSet::new();
        for k in colors.chunks_exact(16) {
            let (r, g, b, a) = (k[8], k[9], k[10], k[11]);
            if a > 0 && b >= 160 && b > r.saturating_add(40) {
                blue_cks.insert(u16::from(k[6]));
            }
        }
        // Check if any short_def uses blade meshes (17, 59, 66, 81, 121, 175, 223, etc.) or blue_cks with life >= 30
        let mut interesting = Vec::new();
        for row in emitters.chunks_exact(112) {
            let sel = half(row, 80)?;
            let def_id = half(row, 76)?;
            if def_id == 0xFFFF { continue; }
            let wide = u32::from_le_bytes(row[84..88].try_into().unwrap()) & 1 != 0;
            if wide { continue; }
            let scale = [
                f32::from_le_bytes(row[48..52].try_into().unwrap()),
                f32::from_le_bytes(row[52..56].try_into().unwrap()),
                f32::from_le_bytes(row[56..60].try_into().unwrap()),
            ];
            for def in short_defs.chunks_exact(56) {
                if half(def, 4)? != def_id { continue; }
                let mesh = half(def, 8)?;
                let life = half(def, 12)?;
                let ck = half(def, 32)?;
                let is_blue = blue_cks.contains(&ck);
                let is_elongated = (scale[2] > scale[0] * 1.8 || scale[1] > scale[0] * 1.8) && scale[0] > 0.0;
                let is_blade_mesh = matches!(mesh, 17 | 59 | 121 | 223 | 175);
                if (is_blue && (life >= 40 || is_blade_mesh || is_elongated)) || (bank_id >= 4096 && is_blue) {
                    interesting.push(format!("sel={sel} def={def_id} m={mesh} life={life} ck={ck} scl=[{:.1},{:.1},{:.1}]", scale[0], scale[1], scale[2]));
                }
            }
        }
        if !interesting.is_empty() {
            println!("  bank {bank_id} (slot={slot}, em={}): {}", counts[0], interesting.join(" | "));
        }
    }
    Ok(())
}
