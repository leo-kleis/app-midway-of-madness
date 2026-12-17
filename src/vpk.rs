use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const VPK_SIGNATURE: u32 = 0x55AA_1234;
const VPK_VERSION_2: u32 = 2;
const VPK_V2_HEADER_SIZE: u64 = 28;
const DIR_ARCHIVE_INDEX: u16 = 0x7FFF;
const ENTRY_TERMINATOR: u16 = 0xFFFF;

#[derive(Debug, Clone)]
struct VpkEntry {
    archive_index: u16,
    entry_offset: u32,
    entry_length: u32,
    preload_data: Vec<u8>,
}

pub struct VpkArchive {
    dir_path: PathBuf,
    tree_end_offset: u64,
    entries: HashMap<String, VpkEntry>,
}

impl VpkArchive {
    pub fn open<P: AsRef<Path>>(dir_vpk_path: P) -> io::Result<Self> {
        let dir_path = dir_vpk_path.as_ref().to_path_buf();
        let mut file = File::open(&dir_path)?;

        let signature = read_u32(&mut file)?;
        let version = read_u32(&mut file)?;
        let tree_size = read_u32(&mut file)?;

        if signature != VPK_SIGNATURE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Invalid VPK signature: 0x{signature:08X}"),
            ));
        }
        if version != VPK_VERSION_2 {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("Unsupported VPK version: {version}"),
            ));
        }

        // Un archivo truncado o danado puede anunciar un arbol enorme: se compara con el tamano
        // real antes de reservar memoria
        if VPK_V2_HEADER_SIZE + u64::from(tree_size) > file.metadata()?.len() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "VPK tree larger than the file"));
        }

        // Saltar el resto de la cabecera v2 (4 campos u32 = 16 bytes)
        file.seek(SeekFrom::Start(VPK_V2_HEADER_SIZE))?;

        let mut tree_buf = vec![0u8; tree_size as usize];
        file.read_exact(&mut tree_buf)?;

        let mut cursor = io::Cursor::new(tree_buf);
        let mut entries = HashMap::new();

        loop {
            let ext = read_cstring(&mut cursor)?;
            if ext.is_empty() {
                break;
            }
            loop {
                let dir = read_cstring(&mut cursor)?;
                if dir.is_empty() {
                    break;
                }
                loop {
                    let filename = read_cstring(&mut cursor)?;
                    if filename.is_empty() {
                        break;
                    }

                    let _crc = read_u32(&mut cursor)?;
                    let preload_bytes = read_u16(&mut cursor)?;
                    let archive_index = read_u16(&mut cursor)?;
                    let entry_offset = read_u32(&mut cursor)?;
                    let entry_length = read_u32(&mut cursor)?;
                    let terminator = read_u16(&mut cursor)?;

                    if terminator != ENTRY_TERMINATOR {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!("Invalid VPK entry terminator: 0x{terminator:04X}"),
                        ));
                    }

                    let mut preload_data = vec![0u8; preload_bytes as usize];
                    if preload_bytes > 0 {
                        cursor.read_exact(&mut preload_data)?;
                    }

                    let full_path = if dir == " " {
                        format!("{filename}.{ext}")
                    } else {
                        format!("{dir}/{filename}.{ext}")
                    }
                    .to_ascii_lowercase();

                    entries.insert(
                        full_path,
                        VpkEntry {
                            archive_index,
                            entry_offset,
                            entry_length,
                            preload_data,
                        },
                    );
                }
            }
        }

        Ok(Self {
            dir_path,
            tree_end_offset: VPK_V2_HEADER_SIZE + u64::from(tree_size),
            entries,
        })
    }

    pub fn read_file(&self, relative_path: &str) -> io::Result<Option<Vec<u8>>> {
        let normalized = relative_path.replace('\\', "/").to_ascii_lowercase();
        let Some(entry) = self.entries.get(&normalized) else {
            return Ok(None);
        };

        let mut out = Vec::with_capacity(entry.preload_data.len() + entry.entry_length as usize);
        out.extend_from_slice(&entry.preload_data);

        if entry.entry_length > 0 {
            let (archive_path, offset) = if entry.archive_index == DIR_ARCHIVE_INDEX {
                (
                    self.dir_path.clone(),
                    self.tree_end_offset + u64::from(entry.entry_offset),
                )
            } else {
                let archive_path = resolve_archive_path(&self.dir_path, entry.archive_index)?;
                (archive_path, u64::from(entry.entry_offset))
            };

            let mut archive_file = File::open(archive_path)?;
            if offset + u64::from(entry.entry_length) > archive_file.metadata()?.len() {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "VPK entry outside its archive"));
            }
            archive_file.seek(SeekFrom::Start(offset))?;
            let mut rest = vec![0u8; entry.entry_length as usize];
            archive_file.read_exact(&mut rest)?;
            out.extend_from_slice(&rest);
        }

        Ok(Some(out))
    }

    pub fn read_text(&self, relative_path: &str) -> io::Result<Option<String>> {
        match self.read_file(relative_path)? {
            Some(bytes) => Ok(Some(decode_valve_text(&bytes))),
            None => Ok(None),
        }
    }
}

pub fn decode_valve_text(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn resolve_archive_path(dir_path: &Path, archive_index: u16) -> io::Result<PathBuf> {
    let file_name = dir_path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid VPK path"))?;
    let stem = file_name
        .strip_suffix("_dir.vpk")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Expected *_dir.vpk"))?;
    let archive_name = format!("{stem}_{archive_index:03}.vpk");
    Ok(dir_path.with_file_name(archive_name))
}

fn read_u16<R: Read>(reader: &mut R) -> io::Result<u16> {
    let mut buf = [0u8; 2];
    reader.read_exact(&mut buf)?;
    Ok(u16::from_le_bytes(buf))
}

fn read_u32<R: Read>(reader: &mut R) -> io::Result<u32> {
    let mut buf = [0u8; 4];
    reader.read_exact(&mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

fn read_cstring<R: Read>(reader: &mut R) -> io::Result<String> {
    let mut bytes = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        reader.read_exact(&mut byte)?;
        if byte[0] == 0 {
            break;
        }
        bytes.push(byte[0]);
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}
