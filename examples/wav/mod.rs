// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Writes sound for the other examples: whole numbers of 24 bits at 48 kHz.

use dspr::samples;

/// A file with any number of channels.
pub fn write<const CHANNELS: usize>(path: &str, frames: &[[f32; CHANNELS]]) -> std::io::Result<()> {
    let mut whole = vec![[0u8; 3]; CHANNELS * frames.len()];
    samples::to_i24(frames.as_flattened(), &mut whole);
    let bytes = whole.as_flattened();
    let mut file = Vec::new();
    file.extend(b"RIFF");
    file.extend((36 + bytes.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0");
    file.extend((CHANNELS as u16).to_le_bytes());
    file.extend(48000u32.to_le_bytes());
    file.extend((48000 * 3 * CHANNELS as u32).to_le_bytes());
    file.extend((3 * CHANNELS as u16).to_le_bytes());
    file.extend(24u16.to_le_bytes());
    file.extend(b"data");
    file.extend((bytes.len() as u32).to_le_bytes());
    file.extend(bytes);
    std::fs::write(path, file)?;
    println!("wrote {path}");
    Ok(())
}

/// Writes to the file named on the command line, if there is one.
#[allow(dead_code)] // One of the examples always writes.
pub fn write_if_asked<const CHANNELS: usize>(frames: &[[f32; CHANNELS]]) -> std::io::Result<()> {
    match std::env::args().nth(1) {
        Some(path) => write(&path, frames),
        None => Ok(()),
    }
}
