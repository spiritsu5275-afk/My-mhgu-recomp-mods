use anyhow::{Context, Result};
use mhf_resource::pac;
use mhfz2mhgu::effects::half;
use std::{fs, path::Path};

fn main() -> Result<()> {
    let dat_dir = Path::new(r"D:\MHF-ZZ-Local\client\dat");
    let bundle = pac::decode(fs::read(dat_dir.join("effect.bin"))?)?;
    let banks = pac::member(&bundle, 18)?;
    let directory = pac::member(&banks, 0)?;
    let bank_count = usize::from(half(&directory, 2)?);
    let slot = directory[4..]
        .chunks_exact(4)
        .take(bank_count)
        .position(|r| r[..2] == 1u16.to_le_bytes() && r[2..] == 3013u16.to_le_bytes())
        .context("missing bank 3013")?;
    let data = pac::member(&banks, slot + 1)?;
    let ver = half(&data, 0)?;
    let counts: [usize; 6] = [
        half(&data, 2)? as usize,
        half(&data, 4)? as usize,
        half(&data, 6)? as usize,
        half(&data, 8)? as usize,
        half(&data, 10)? as usize,
        half(&data, 12)? as usize,
    ];
    println!("Bank 3013 ver={ver}, size={}, counts [em, vec, col, mkey, short, wide] = {counts:?}", data.len());
    let mut tail = &data[28..];
    let strides = [112, 24, 16, 16, 56, 140];
    let mut tables = [&[][..]; 6];
    for i in 0..6 {
        let (t, rest) = tail.split_at(counts[i] * strides[i]);
        tables[i] = t;
        tail = rest;
    }
    let [emitters, vectors, colors, mesh_keys, short_defs, wide_defs] = tables;

    println!("\n=== Emitters ({}) ===", counts[0]);
    for (idx, row) in emitters.chunks_exact(112).enumerate() {
        let pos = [
            f32::from_le_bytes(row[0..4].try_into().unwrap()),
            f32::from_le_bytes(row[4..8].try_into().unwrap()),
            f32::from_le_bytes(row[8..12].try_into().unwrap()),
        ];
        let rot = [
            f32::from_le_bytes(row[24..28].try_into().unwrap()),
            f32::from_le_bytes(row[28..32].try_into().unwrap()),
            f32::from_le_bytes(row[32..36].try_into().unwrap()),
        ];
        let scl = [
            f32::from_le_bytes(row[48..52].try_into().unwrap()),
            f32::from_le_bytes(row[52..56].try_into().unwrap()),
            f32::from_le_bytes(row[56..60].try_into().unwrap()),
        ];
        let def_id = half(row, 76)?;
        let delay = half(row, 78)?;
        let sel = half(row, 80)?;
        let flags = u32::from_le_bytes(row[84..88].try_into().unwrap());
        let cnt = half(row, 88)?;
        let rate = f32::from_le_bytes(row[92..96].try_into().unwrap());
        println!("  em[{idx:02}] sel={sel:2} def={def_id:5} flags=0x{flags:04x} delay={delay:3} cnt={cnt} rate={rate:.2} pos=[{:.1},{:.1},{:.1}] rot=[{:.2},{:.2},{:.2}] scl=[{:.1},{:.1},{:.1}]",
            pos[0], pos[1], pos[2], rot[0], rot[1], rot[2], scl[0], scl[1], scl[2]);
    }

    println!("\n=== Short defs ({}) ===", counts[4]);
    for (idx, def) in short_defs.chunks_exact(56).enumerate() {
        let flags = u32::from_le_bytes(def[0..4].try_into().unwrap());
        let id = half(def, 4)?;
        let src_bank = half(def, 6)?;
        let mesh = half(def, 8)?;
        let mkey = half(def, 10)?;
        let life = half(def, 12)?;
        let mov = half(def, 14)?;
        let rot = half(def, 16)?;
        let scl = half(def, 18)?;
        let blend = def[21];
        let uv_mode = def[22];
        let uv_p1 = i32::from_le_bytes(def[24..28].try_into().unwrap());
        let uv_p2 = i32::from_le_bytes(def[28..32].try_into().unwrap());
        let ck = half(def, 32)?;
        let depth = half(def, 34)?;
        let track = half(def, 36)?;
        let lrot = half(def, 38)?;
        let soft = f32::from_le_bytes(def[40..44].try_into().unwrap());
        println!("  short[{idx:02}] id={id:2} bank={src_bank} m={mesh:3} mkey={mkey} life={life:3} blend={blend} uv={uv_mode}({uv_p1},{uv_p2}) ck={ck} mov={mov} rot={rot} lrot={lrot} scl={scl} depth={depth} track={track} soft={soft:.3} flags=0x{flags:04x}");
    }

    println!("\n=== Wide defs ({}) ===", counts[5]);
    for (idx, def) in wide_defs.chunks_exact(140).enumerate() {
        let flags = u32::from_le_bytes(def[0..4].try_into().unwrap());
        let id = half(def, 4)?;
        let mesh = half(def, 8)?;
        let life = half(def, 12)?;
        let blend = def[107];
        let uv_mode = def[108];
        let ck = half(def, 110)?;
        println!("  wide[{idx:02}] id={id:2} m={mesh:3} life={life:3} blend={blend} uv={uv_mode} ck={ck} flags=0x{flags:04x}");
    }

    println!("\n=== Colors ({}) ===", counts[2]);
    let mut cur_ck = 9999u16;
    for k in colors.chunks_exact(16) {
        let ck = u16::from(k[6]);
        if ck != cur_ck {
            if cur_ck != 9999 { println!(); }
            print!("  ck={ck:2}:");
            cur_ck = ck;
        }
        let t = u32::from_le_bytes(k[0..4].try_into().unwrap());
        print!(" (t={t},[{},{},{},{}])", k[8], k[9], k[10], k[11]);
    }
    println!();

    println!("\n=== Vectors ({}) ===", counts[1]);
    let mut cur_vk = 9999u16;
    for k in vectors.chunks_exact(24) {
        let vk = u16::from(k[18]);
        if vk != cur_vk {
            if cur_vk != 9999 { println!(); }
            print!("  vk={vk:2}(f=0x{:02x}):", k[16]);
            cur_vk = vk;
        }
        let x = f32::from_le_bytes(k[0..4].try_into().unwrap());
        let y = f32::from_le_bytes(k[4..8].try_into().unwrap());
        let z = f32::from_le_bytes(k[8..12].try_into().unwrap());
        let t = u32::from_le_bytes(k[12..16].try_into().unwrap());
        print!(" (t={t},[{x:.2},{y:.2},{z:.2}])");
    }
    println!();

    println!("\n=== Mesh/Track Keys ({}) ===", counts[3]);
    for k in mesh_keys.chunks_exact(16) {
        let t = u32::from_le_bytes(k[0..4].try_into().unwrap());
        let f = half(k, 4)?;
        let id = half(k, 6)?;
        let val = u32::from_le_bytes(k[8..12].try_into().unwrap());
        println!("  key id={id} t={t} f=0x{f:04x} val={val}");
    }
    Ok(())
}
