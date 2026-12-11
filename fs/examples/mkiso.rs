//! Makes a small CD image (ISO 9660 with Rock Ridge names) for the smoke test:
//! `mkiso <out.iso> <host file>=<name> ...`. All files go into the root directory.

use std::{env, fs, process};

const BLOCK: usize = 2048;
const ROOT: u32 = 18;

fn both16(data: &mut [u8], at: usize, value: u16) {
    data[at..at + 2].copy_from_slice(&value.to_le_bytes());
    data[at + 2..at + 4].copy_from_slice(&value.to_be_bytes());
}

fn both32(data: &mut [u8], at: usize, value: u32) {
    data[at..at + 4].copy_from_slice(&value.to_le_bytes());
    data[at + 4..at + 8].copy_from_slice(&value.to_be_bytes());
}

/// Appends a directory record with a short name and a Rock Ridge name.
fn record(dir: &mut Vec<u8>, block: u32, size: u32, is_dir: bool, short: &[u8], long: &[u8]) {
    let mut system_use = Vec::new();
    if short == [0] && block == ROOT && dir.is_empty() {
        system_use.extend_from_slice(&[b'S', b'P', 7, 1, 0xBE, 0xEF, 0]);
    }
    if !long.is_empty() {
        system_use.extend_from_slice(&[b'N', b'M', 5 + long.len() as u8, 1, 0]);
        system_use.extend_from_slice(long);
    }
    let pad = usize::from(short.len() % 2 == 0);
    let len = 33 + short.len() + pad + system_use.len();
    let len = len + len % 2;
    let mut data = vec![0; len];
    data[0] = len as u8;
    both32(&mut data, 2, block);
    both32(&mut data, 10, size);
    data[25] = if is_dir { 2 } else { 0 };
    both16(&mut data, 28, 1);
    data[32] = short.len() as u8;
    data[33..33 + short.len()].copy_from_slice(short);
    data[33 + short.len() + pad..][..system_use.len()].copy_from_slice(&system_use);
    dir.extend_from_slice(&data);
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some((out, files)) = args.split_first() else {
        eprintln!("usage: mkiso <out.iso> <host file>=<name> ...");
        process::exit(2);
    };
    let mut dir = Vec::new();
    record(&mut dir, ROOT, BLOCK as u32, true, &[0], b"");
    record(&mut dir, ROOT, BLOCK as u32, true, &[1], b"");
    let mut data = Vec::new();
    for (i, file) in files.iter().enumerate() {
        let (host, name) = file.split_once('=').expect("<host file>=<name>");
        let contents = fs::read(host).expect("readable file");
        let block = ROOT + 1 + (data.len() / BLOCK) as u32;
        let short = format!("FILE{i}.;1");
        record(
            &mut dir,
            block,
            contents.len() as u32,
            false,
            short.as_bytes(),
            name.as_bytes(),
        );
        data.extend_from_slice(&contents);
        data.resize(data.len().div_ceil(BLOCK) * BLOCK, 0);
    }
    assert!(dir.len() <= BLOCK, "too many files for one directory block");
    let blocks = ROOT as usize + 1 + data.len() / BLOCK;
    let mut image = vec![0; blocks * BLOCK];
    let primary = &mut image[16 * BLOCK..17 * BLOCK];
    primary[0] = 1;
    primary[1..6].copy_from_slice(b"CD001");
    primary[6] = 1;
    primary[40..72].fill(b' ');
    primary[40..45].copy_from_slice(b"SMOKE");
    both32(primary, 80, blocks as u32);
    both16(primary, 120, 1);
    both16(primary, 124, 1);
    both16(primary, 128, BLOCK as u16);
    let mut root = Vec::new();
    record(&mut root, ROOT, BLOCK as u32, true, &[0], b"");
    primary[156..156 + 34].copy_from_slice(&root[..34]);
    primary[156] = 34;
    primary[881] = 1;
    let last = &mut image[17 * BLOCK..18 * BLOCK];
    last[0] = 255;
    last[1..6].copy_from_slice(b"CD001");
    last[6] = 1;
    image[ROOT as usize * BLOCK..][..dir.len()].copy_from_slice(&dir);
    image[(ROOT as usize + 1) * BLOCK..].copy_from_slice(&data);
    fs::write(out, image).expect("writable image");
}
