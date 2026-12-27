//! Helpers for the files that the kernel makes up while they are read.

use std::{
    fs::File,
    io,
    os::{
        fd::{AsFd, OwnedFd},
        unix::fs::FileExt,
    },
};

use rustix::{
    fs::{Mode, OFlags, RawDir, SeekFrom, openat, seek},
    path::Arg,
};

/// Open a folder. Opening files relative to it saves the kernel from walking the whole path each time.
pub fn open_folder(at: impl AsFd, path: impl Arg) -> io::Result<OwnedFd> {
    Ok(openat(at, path, OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC, Mode::empty())?)
}

/// Open a file for reading.
pub fn open_file(at: impl AsFd, path: impl Arg) -> io::Result<File> {
    Ok(openat(at, path, OFlags::RDONLY | OFlags::CLOEXEC, Mode::empty())?.into())
}

/// Read a whole file from its start, also when it was read before.
///
/// Kernel files don't know their size, so this reads until nothing more comes.
pub fn read_again<'a>(file: &File, buffer: &'a mut Vec<u8>) -> io::Result<&'a [u8]> {
    let mut filled = 0;
    loop {
        if filled == buffer.len() {
            buffer.resize((filled * 2).max(4096), 0);
        }
        match file.read_at(&mut buffer[filled..], filled as u64) {
            Ok(0) => return Ok(&buffer[..filled]),
            Ok(count) => filled += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

/// List the entries of a folder whose names are numbers, lowest first: processes, or open files.
///
/// `space` is only there to be used again.
pub fn list_numbers(folder: &OwnedFd, space: &mut Vec<u8>, numbers: &mut Vec<u32>) -> io::Result<()> {
    numbers.clear();
    space.reserve(32 * 1024);
    seek(folder, SeekFrom::Start(0))?;
    let mut entries = RawDir::new(folder, space.spare_capacity_mut());
    while let Some(entry) = entries.next() {
        let entry = entry?;
        let name = entry.file_name().to_bytes();
        if name.iter().all(u8::is_ascii_digit) {
            numbers.push(number(name) as u32);
        }
    }
    numbers.sort_unstable();
    Ok(())
}

/// The number at the start of a text that the kernel wrote. 0 when there is none, or a negative one.
pub fn number(text: &[u8]) -> u64 {
    text.iter()
        .take_while(|byte| byte.is_ascii_digit())
        .fold(0, |number, digit| number.wrapping_mul(10).wrapping_add(u64::from(digit - b'0')))
}
