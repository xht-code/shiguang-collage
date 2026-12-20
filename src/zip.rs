/// Minimal store-mode ZIP writer (UTF-8 names, CRC32, no compression) for batch exports.
pub struct ZipEntry {
    pub name: String,
    pub data: Vec<u8>,
}

fn dos_date_time(unix_secs: u64) -> (u16, u16) {
    // Convert unix seconds to UTC date/time fields. (Local timezone handling is unnecessary for archives.)
    let days = (unix_secs / 86_400) as i64;
    let secs_of_day = (unix_secs % 86_400) as u32;
    let (h, m, s) = (
        secs_of_day / 3600,
        (secs_of_day % 3600) / 60,
        secs_of_day % 60,
    );
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (if mo <= 2 { y + 1 } else { y }).clamp(1980, 2107) as u32;
    let date = (((year - 1980) << 9) | ((mo as u32) << 5) | d as u32) as u16;
    let time = ((h << 11) | (m << 5) | (s >> 1)) as u16;
    (date, time)
}

pub fn build_zip(entries: &[ZipEntry], now_unix_secs: u64) -> Vec<u8> {
    let (date, time) = dos_date_time(now_unix_secs);
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    let mut offset: u32 = 0;

    for entry in entries {
        let name = entry.name.as_bytes();
        let data = &entry.data;
        let crc = crc32fast::hash(data);
        let size = data.len() as u32;

        let local_offset = offset;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0x0800u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&time.to_le_bytes());
        out.extend_from_slice(&date.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(data);
        offset = offset.wrapping_add(30 + name.len() as u32 + size);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&time.to_le_bytes());
        central.extend_from_slice(&date.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name);
    }

    let central_size = central.len() as u32;
    let central_offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Reads a store-mode ZIP produced by [`build_zip`]; returns (name, bytes) pairs.
#[cfg(test)]
pub fn read_zip(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 30 <= bytes.len()
        && u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap()) == 0x0403_4b50
    {
        let method = u16::from_le_bytes(bytes[i + 8..i + 10].try_into().unwrap());
        if method != 0 {
            return Err("only store-mode entries are supported".into());
        }
        let crc = u32::from_le_bytes(bytes[i + 14..i + 18].try_into().unwrap());
        let size = u32::from_le_bytes(bytes[i + 18..i + 22].try_into().unwrap()) as usize;
        let name_len = u16::from_le_bytes(bytes[i + 26..i + 28].try_into().unwrap()) as usize;
        let extra_len = u16::from_le_bytes(bytes[i + 28..i + 30].try_into().unwrap()) as usize;
        let name_start = i + 30;
        let name = String::from_utf8(bytes[name_start..name_start + name_len].to_vec())
            .map_err(|e| e.to_string())?;
        let data_start = name_start + name_len + extra_len;
        let data = bytes[data_start..data_start + size].to_vec();
        if crc32fast::hash(&data) != crc {
            return Err(format!("crc mismatch for {name}"));
        }
        out.push((name, data));
        i = data_start + size;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_roundtrip() {
        let entries = vec![
            ZipEntry {
                name: "成品-第一张.png".into(),
                data: vec![1, 2, 3, 4, 5],
            },
            ZipEntry {
                name: "second.jpg".into(),
                data: vec![9; 300],
            },
        ];
        let zip = build_zip(&entries, 1_795_000_000);
        assert_eq!(&zip[0..4], &[0x50, 0x4b, 0x03, 0x04]);
        let back = read_zip(&zip).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].0, "成品-第一张.png");
        assert_eq!(back[0].1, vec![1, 2, 3, 4, 5]);
        assert_eq!(back[1].1, vec![9; 300]);
        // EOCD signature present at the end.
        assert_eq!(
            &zip[zip.len() - 22..zip.len() - 18],
            &[0x50, 0x4b, 0x05, 0x06]
        );
    }

    #[test]
    fn dos_datetime_known_value() {
        // 2023-11-14 22:13:20 UTC
        let (date, time) = dos_date_time(1_700_000_000);
        assert_eq!(date, ((2023 - 1980) << 9) | (11 << 5) | 14);
        assert_eq!(time, (22 << 11) | (13 << 5) | (20 >> 1));
    }
}
