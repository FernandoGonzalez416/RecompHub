use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ShortcutInfo {
    pub target_path: String,
    pub working_dir: Option<String>,
    pub args: Option<String>,
}

/// Parses a Windows `.url` internet shortcut file.
pub fn parse_url_file(path: &Path) -> Option<ShortcutInfo> {
    let content = fs::read_to_string(path).ok()?;
    let mut url = None;
    let mut working_dir = None;
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("URL=").or_else(|| trimmed.strip_prefix("url=")) {
            url = Some(rest.trim().to_string());
        } else if let Some(rest) = trimmed
            .strip_prefix("WorkingDirectory=")
            .or_else(|| trimmed.strip_prefix("workingdirectory="))
        {
            let v = rest.trim();
            if !v.is_empty() {
                working_dir = Some(v.to_string());
            }
        }
    }
    url.map(|u| ShortcutInfo {
        target_path: u,
        working_dir,
        args: None,
    })
}

/// Pure-Rust parser for Windows `.lnk` (MS-SHLLINK) binary files.
/// Avoids spawning PowerShell/COM so scanning dozens of shortcuts takes <1 ms.
pub fn parse_lnk_file(path: &Path) -> Option<ShortcutInfo> {
    let bytes = fs::read(path).ok()?;
    if bytes.len() < 76 {
        return None;
    }

    // HeaderSize must be 0x0000004C
    let header_size = read_u32(&bytes, 0)?;
    if header_size != 0x4C {
        return None;
    }

    let link_flags = read_u32(&bytes, 0x14)?;
    let has_link_target_id_list = (link_flags & 0x01) != 0;
    let has_link_info = (link_flags & 0x02) != 0;
    let has_name = (link_flags & 0x04) != 0;
    let has_relative_path = (link_flags & 0x08) != 0;
    let has_working_dir = (link_flags & 0x10) != 0;
    let has_arguments = (link_flags & 0x20) != 0;
    let is_unicode = (link_flags & 0x80) != 0;

    let mut pos = 76usize;

    // Skip LinkTargetIDList
    if has_link_target_id_list {
        let id_list_size = read_u16(&bytes, pos)? as usize;
        pos = pos.checked_add(2 + id_list_size)?;
    }

    let mut target_path: Option<String> = None;

    // Parse LinkInfo
    if has_link_info && pos + 4 <= bytes.len() {
        let link_info_size = read_u32(&bytes, pos)? as usize;
        if link_info_size >= 28 && pos + link_info_size <= bytes.len() {
            let info = &bytes[pos..pos + link_info_size];
            let link_info_header_size = read_u32(info, 4).unwrap_or(0);
            let link_info_flags = read_u32(info, 8).unwrap_or(0);
            let has_volume_id_and_local_base = (link_info_flags & 0x01) != 0;

            if has_volume_id_and_local_base {
                // Prefer Unicode LocalBasePathOffset if present (header size >= 0x24)
                if link_info_header_size >= 0x24 && info.len() >= 36 {
                    let unicode_base_off = read_u32(info, 28).unwrap_or(0) as usize;
                    if unicode_base_off > 0 && unicode_base_off < info.len() {
                        target_path = read_utf16_cstr(&info[unicode_base_off..]);
                    }
                }
                if target_path.is_none() {
                    let local_base_off = read_u32(info, 16).unwrap_or(0) as usize;
                    if local_base_off > 0 && local_base_off < info.len() {
                        target_path = read_ansi_cstr(&info[local_base_off..]);
                    }
                }

                // Append CommonPathSuffix if present
                let suffix = if link_info_header_size >= 0x24 && info.len() >= 36 {
                    let unicode_suffix_off = read_u32(info, 32).unwrap_or(0) as usize;
                    if unicode_suffix_off > 0 && unicode_suffix_off < info.len() {
                        read_utf16_cstr(&info[unicode_suffix_off..])
                    } else {
                        None
                    }
                } else {
                    let suffix_off = read_u32(info, 24).unwrap_or(0) as usize;
                    if suffix_off > 0 && suffix_off < info.len() {
                        read_ansi_cstr(&info[suffix_off..])
                    } else {
                        None
                    }
                };

                if let (Some(base), Some(suf)) = (target_path.as_ref(), suffix.as_ref()) {
                    if !suf.is_empty() && !base.ends_with(suf) {
                        target_path = Some(format!("{}{}", base, suf));
                    }
                }
            }
        }
        pos = pos.checked_add(link_info_size)?;
    }

    // StringData section
    if has_name {
        let _ = read_string_data(&bytes, &mut pos, is_unicode);
    }

    let relative_path = if has_relative_path {
        read_string_data(&bytes, &mut pos, is_unicode)
    } else {
        None
    };

    let working_dir = if has_working_dir {
        read_string_data(&bytes, &mut pos, is_unicode)
    } else {
        None
    };

    let args = if has_arguments {
        read_string_data(&bytes, &mut pos, is_unicode)
    } else {
        None
    };

    // Fallback to RelativePath resolved against the .lnk's parent folder
    if target_path.as_deref().unwrap_or("").is_empty() {
        if let (Some(rel), Some(parent)) = (relative_path.as_deref(), path.parent()) {
            let joined = parent.join(rel);
            target_path = Some(normalize_path(&joined));
        }
    }

    let final_target = target_path?.trim().to_string();
    if final_target.is_empty() {
        return None;
    }

    Some(ShortcutInfo {
        target_path: final_target,
        working_dir: working_dir.filter(|w| !w.trim().is_empty()),
        args: args.filter(|a| !a.trim().is_empty()),
    })
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    let slice = data.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    let slice = data.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_ansi_cstr(data: &[u8]) -> Option<String> {
    let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
    let s = String::from_utf8_lossy(&data[..end]).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn read_utf16_cstr(data: &[u8]) -> Option<String> {
    let mut u16s = Vec::new();
    let mut i = 0;
    while i + 1 < data.len() {
        let code = u16::from_le_bytes([data[i], data[i + 1]]);
        if code == 0 {
            break;
        }
        u16s.push(code);
        i += 2;
    }
    let s = String::from_utf16_lossy(&u16s).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn read_string_data(data: &[u8], pos: &mut usize, is_unicode: bool) -> Option<String> {
    let count = read_u16(data, *pos)? as usize;
    *pos = (*pos).checked_add(2)?;
    if is_unicode {
        let byte_len = count.checked_mul(2)?;
        let slice = data.get(*pos..*pos + byte_len)?;
        *pos += byte_len;
        let u16s: Vec<u16> = slice
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Some(String::from_utf16_lossy(&u16s))
    } else {
        let slice = data.get(*pos..*pos + count)?;
        *pos += count;
        Some(String::from_utf8_lossy(slice).to_string())
    }
}

fn normalize_path(p: &Path) -> String {
    let mut buf = PathBuf::new();
    for comp in p.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                buf.pop();
            }
            c => buf.push(c.as_os_str()),
        }
    }
    buf.to_string_lossy().to_string()
}
