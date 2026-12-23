use crate::types::Epc;

/// Why a value is not a valid property map.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PropertyMapError {
    /// The value has no property count.
    #[error("property map is empty")]
    Empty,
    /// The value does not have the length that its property count requires.
    #[error("property map should be {expected} bytes long, got {actual}")]
    Length {
        /// Length implied by the property count.
        expected: usize,
        /// Length received.
        actual: usize,
    },
}

/// Decodes the value of EPC `9D`, `9E` or `9F` into sorted property codes.
///
/// Fewer than 16 properties are sent as a list, 16 or more as a 16-byte bitmap. The count is not
/// checked against the bitmap: the bitmap is what names the properties.
pub fn decode_property_map(value: &[u8]) -> Result<Vec<Epc>, PropertyMapError> {
    let (&count, body) = value.split_first().ok_or(PropertyMapError::Empty)?;
    let is_list = count < 16;
    let expected = 1 + if is_list { usize::from(count) } else { 16 };
    if value.len() != expected {
        return Err(PropertyMapError::Length {
            expected,
            actual: value.len(),
        });
    }
    let mut epcs: Vec<Epc> = if is_list {
        body.iter().copied().map(Epc).collect()
    } else {
        // The byte position is the low digit of the code and the bit position the high digit.
        (0x80..=0xFF)
            .filter(|epc| body[usize::from(epc & 0x0F)] >> ((epc >> 4) - 8) & 1 == 1)
            .map(Epc)
            .collect()
    };
    epcs.sort_unstable();
    Ok(epcs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(map: &str, expected: &str) {
        let epcs = decode_property_map(&hex::decode(map).unwrap()).unwrap();
        let text: Vec<String> = epcs.iter().map(Epc::to_string).collect();
        assert_eq!(text.join(" "), expected);
    }

    #[test]
    fn real_list_maps() {
        check("0280D5", "80 D5");
        check("00", "");
        check(
            "0C808283888A9D9E9FD3D4D6D7",
            "80 82 83 88 8A 9D 9E 9F D3 D4 D6 D7",
        );
        check(
            "0C808188AAABC1C2CFDAF0F2F4",
            "80 81 88 AA AB C1 C2 CF DA F0 F2 F4",
        );
        check("06819798A0C1F1", "81 97 98 A0 C1 F1");
    }

    #[test]
    fn real_bitmap_maps() {
        check(
            "110011900080000062C220244440000000",
            "81 97 98 AA AB C1 C2 D7 D9 DA E7 E8 EB EC F2 F4 F8",
        );
        check(
            "34A515F525C4C46142F715256461230212",
            "80 81 82 83 86 88 89 8A 8C 8D 97 98 9D 9E 9F A0 A1 A2 A3 A4 A5 A8 A9 AA AB C1 C2 \
             C8 C9 CF D0 D2 D3 D6 D8 DA DB DC DD E2 E4 E5 E6 E7 E8 EB EC F0 F2 F4 F5 F8",
        );
        check(
            "23FDF91D59088001024301010001030202",
            "80 81 82 83 86 88 89 8A 8C 8D 97 98 9D 9E 9F A0 A2 B0 B1 B2 B3 B4 C0 C1 C2 C3 D0 \
             D1 E0 E1 E3 E8 F0 F1 F5",
        );
        check(
            "1661010141008081424301010001030202",
            "80 81 82 83 86 88 89 8A 8C 8D 97 98 9D 9E 9F D0 E0 E3 E7 E8 F5 F6",
        );
    }

    #[test]
    fn wrong_lengths_are_errors() {
        assert_eq!(decode_property_map(&[]), Err(PropertyMapError::Empty));
        for bytes in [&[2, 0x80][..], &[1, 0x80, 0x81], &[16; 16], &[16; 18]] {
            assert!(matches!(
                decode_property_map(bytes),
                Err(PropertyMapError::Length { .. })
            ));
        }
    }
}
