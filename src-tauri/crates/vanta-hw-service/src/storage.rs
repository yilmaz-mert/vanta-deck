//! Windows' answers about a drive (`IOCTL_STORAGE_QUERY_PROPERTY`), as bytes.
//! Asking is the binary's job; understanding them is tested here. Works for
//! NVMe and most SATA drives without a driver and without writing anything.

use crate::model::DriveReading;

pub const QUERY_PROPERTY: u32 = 0x002D_1400;
/// `STORAGE_PROPERTY_ID`.
pub const DEVICE_PROPERTY: u32 = 0;
pub const TEMPERATURE_PROPERTY: u32 = 52;
/// Enough for either answer.
pub const ANSWER_BYTES: usize = 1024;

const BUS_TYPE_NVME: u32 = 17;
const TEMPERATURE_HEADER: usize = 24;
const TEMPERATURE_ENTRY: usize = 16;
/// "Not measured".
const NO_TEMPERATURE: i16 = i16::MIN;

/// `STORAGE_PROPERTY_QUERY`: which property, and the standard query.
pub fn query(property: u32) -> [u8; 12] {
    let mut bytes = [0; 12];
    for (to, from) in bytes.iter_mut().zip(property.to_le_bytes()) {
        *to = from;
    }
    bytes
}

/// `STORAGE_DEVICE_DESCRIPTOR` → name and bus. `None` for a device that is
/// not a disk or an answer that is not one.
pub fn parse_device(answer: &[u8]) -> Option<DriveReading> {
    const DISK: u8 = 0;
    if *answer.get(8)? != DISK {
        return None;
    }
    let vendor = text(answer, u32_at(answer, 12)?);
    let product = text(answer, u32_at(answer, 16)?);
    let name = [vendor, product].into_iter().flatten().collect::<Vec<_>>().join(" ");
    Some(DriveReading { name, nvme: u32_at(answer, 28)? == BUS_TYPE_NVME, temp_c: None })
}

/// `STORAGE_TEMPERATURE_DATA_DESCRIPTOR` → the composite temperature (the
/// first sensor), else the hottest.
pub fn parse_temperature(answer: &[u8]) -> Option<f32> {
    let count = usize::from(u16::from_le_bytes([*answer.get(12)?, *answer.get(13)?]));
    let temps: Vec<(u16, i16)> = answer
        .get(TEMPERATURE_HEADER..)?
        .chunks_exact(TEMPERATURE_ENTRY)
        .take(count)
        .filter_map(|entry| match entry {
            [i0, i1, t0, t1, ..] => Some((u16::from_le_bytes([*i0, *i1]), i16::from_le_bytes([*t0, *t1]))),
            _ => None,
        })
        .filter(|(_, temp)| *temp != NO_TEMPERATURE && (1..=120).contains(temp))
        .collect();
    let composite = temps.iter().find(|(index, _)| *index == 0);
    composite.or_else(|| temps.iter().max_by_key(|(_, temp)| *temp)).map(|(_, temp)| f32::from(*temp))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..at + 4)?.try_into().ok().map(u32::from_le_bytes)
}

/// A text inside the answer; offset 0 = none.
fn text(answer: &[u8], offset: u32) -> Option<String> {
    let offset = usize::try_from(offset).ok().filter(|offset| *offset > 0)?;
    let bytes = answer.get(offset..)?;
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    let text: String = String::from_utf8_lossy(bytes.get(..end)?).chars().filter(|c| !c.is_control()).collect();
    Some(text.trim().to_owned()).filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(kind: u8, vendor: &str, product: &str, bus: u32) -> Vec<u8> {
        let mut bytes = vec![0; 40];
        bytes[8] = kind;
        let mut put = |at: usize, text: &str| {
            if !text.is_empty() {
                let offset = u32::try_from(bytes.len()).unwrap_or(0).to_le_bytes();
                bytes[at..at + 4].copy_from_slice(&offset);
                bytes.extend(text.bytes().chain([0]));
            }
        };
        put(12, vendor);
        put(16, product);
        bytes[28..32].copy_from_slice(&bus.to_le_bytes());
        bytes
    }

    fn temperature(entries: &[(u16, i16)]) -> Vec<u8> {
        let mut bytes = vec![0; TEMPERATURE_HEADER];
        bytes[12..14].copy_from_slice(&u16::try_from(entries.len()).unwrap_or(0).to_le_bytes());
        for (index, temp) in entries {
            bytes.extend(index.to_le_bytes());
            bytes.extend(temp.to_le_bytes());
            bytes.extend([0; 12]);
        }
        // The buffer is larger than the answer.
        bytes.extend([0; 64]);
        bytes
    }

    #[test]
    fn a_query_is_the_property_and_zeros() {
        assert_eq!(query(TEMPERATURE_PROPERTY), [52, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn a_drive_has_a_name_and_a_bus() {
        let nvme = parse_device(&device(0, "", "  Samsung SSD 990 PRO 2TB  ", 17));
        assert_eq!(nvme, Some(DriveReading { name: "Samsung SSD 990 PRO 2TB".into(), nvme: true, temp_c: None }));
        let sata = parse_device(&device(0, "ATA", "CT1000MX500SSD1", 11));
        assert_eq!(sata.map(|d| (d.name, d.nvme)), Some(("ATA CT1000MX500SSD1".into(), false)));
        assert_eq!(parse_device(&device(5, "", "DVD", 11)), None, "not a disk");
    }

    #[test]
    fn an_offset_outside_the_answer_is_no_text() {
        let mut bytes = device(0, "", "X", 17);
        bytes[16..20].copy_from_slice(&9000u32.to_le_bytes());
        assert_eq!(parse_device(&bytes).map(|d| d.name), Some(String::new()));
        assert_eq!(parse_device(&[0; 10]), None);
        assert_eq!(parse_device(&[]), None);
    }

    #[test]
    fn the_first_sensor_is_the_drives_temperature() {
        assert_eq!(parse_temperature(&temperature(&[(0, 45), (1, 45), (2, 61)])), Some(45.0));
        assert_eq!(parse_temperature(&temperature(&[(1, 40), (2, 61)])), Some(61.0), "no composite");
        assert_eq!(parse_temperature(&temperature(&[(0, i16::MIN), (1, 39)])), Some(39.0));
        assert_eq!(parse_temperature(&temperature(&[(0, 0)])), None, "0 °C is no reading");
        assert_eq!(parse_temperature(&temperature(&[])), None);
        assert_eq!(parse_temperature(&[0; 13]), None);
        assert_eq!(parse_temperature(&temperature(&[(0, 45)])[..30]), None, "cut off");
    }
}
