use super::{take_entity, EntityRecord, Group};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DxfLayerStyle {
    pub color: Option<[u8; 3]>,
    pub visible: bool,
}

pub(super) fn read_table<'a>(mut groups: &'a [Group<'a>]) -> BTreeMap<String, DxfLayerStyle> {
    let mut styles = BTreeMap::new();
    while let Ok(Some(EntityRecord {
        entity,
        fields,
        rest,
    })) = take_entity(groups)
    {
        groups = rest;
        if !entity.is(0, "LAYER") {
            continue;
        }
        let Some(name) = fields.get(2) else {
            continue;
        };
        let index = fields
            .get(62)
            .and_then(|value| value.parse::<i16>().ok())
            .unwrap_or(7);
        let flags = fields.flags(70).unwrap_or(0);
        let color = fields
            .get(420)
            .and_then(|value| value.parse::<u32>().ok())
            .filter(|value| *value <= 0x00ff_ffff)
            .map(|value| {
                let [_, r, g, b] = value.to_be_bytes();
                [r, g, b]
            })
            .or_else(|| indexed_color(index.unsigned_abs()));
        let key: String = name.chars().take(64).collect::<String>().to_lowercase();
        styles.entry(key).or_insert(DxfLayerStyle {
            color,
            visible: index >= 0 && flags & 1 == 0,
        });
    }
    styles
}

fn indexed_color(index: u16) -> Option<[u8; 3]> {
    let channel = match index {
        1 => [255, 0, 0],
        2 => [255, 255, 0],
        3 => [0, 255, 0],
        4 => [0, 255, 255],
        5 => [0, 0, 255],
        6 => [255, 0, 255],
        8 => [128; 3],
        9 => [192; 3],
        10..=249 => {
            let hue = (index - 10) / 10;
            let tone = (index - 10) % 10;
            let value = [255, 165, 127, 76, 38][(tone / 2) as usize];
            let step = hue % 4;
            let up = value * step / 4;
            let down = value * (4 - step) / 4;
            let rgb = match hue / 4 {
                0 => [value, up, 0],
                1 => [down, value, 0],
                2 => [0, value, up],
                3 => [0, down, value],
                4 => [up, 0, value],
                _ => [value, 0, down],
            };
            rgb.map(|channel| {
                if tone.is_multiple_of(2) {
                    channel as u8
                } else {
                    ((channel + value) / 2) as u8
                }
            })
        }
        250..=255 => {
            [[0; 3], [101; 3], [102; 3], [153; 3], [204; 3], [255; 3]][(index - 250) as usize]
        }
        // Index 7 is the background-dependent foreground color.
        _ => return None,
    };
    Some(channel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dxf::{read_ascii, write_ascii_with_layer_styles};

    #[test]
    fn layer_styles_prefer_true_color_and_preserve_visibility_on_round_trip() {
        let input = concat!(
            "0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n70\n4\n",
            "0\nLAYER\n2\nFinish\n70\n0\n62\n-1\n420\n2113728\n",
            "0\nLAYER\n2\nFraming\n70\n1\n62\n30\n",
            "0\nLAYER\n2\nForeground\n70\n2\n62\n7\n",
            "0\nLAYER\n2\nDefaulted\n70\n0\n62\n3\n420\n16777216\n",
            "0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
            "0\nPOINT\n8\nfinish\n10\n1\n20\n2\n",
            "0\nPOINT\n8\nFraming\n10\n3\n20\n4\n",
            "0\nPOINT\n8\nForeground\n10\n5\n20\n6\n",
            "0\nPOINT\n8\nDefaulted\n10\n7\n20\n8\n0\nENDSEC\n0\nEOF\n",
        );
        let drawing = read_ascii(input.as_bytes()).unwrap();
        let expected = BTreeMap::from([
            (
                "finish".into(),
                DxfLayerStyle {
                    color: Some([32, 64, 192]),
                    visible: false,
                },
            ),
            (
                "framing".into(),
                DxfLayerStyle {
                    color: Some([255, 127, 0]),
                    visible: false,
                },
            ),
            (
                "foreground".into(),
                DxfLayerStyle {
                    color: None,
                    visible: true,
                },
            ),
            (
                "defaulted".into(),
                DxfLayerStyle {
                    color: Some([0, 255, 0]),
                    visible: true,
                },
            ),
        ]);
        assert_eq!(drawing.layer_styles, expected);
        assert_eq!(drawing.entities.len(), 4);
        let output =
            write_ascii_with_layer_styles(&drawing.entities, &drawing.layer_styles).unwrap();
        let reopened = read_ascii(output.as_bytes()).unwrap();
        assert_eq!(reopened.entities.len(), 4);
        for (layer, style) in expected {
            assert_eq!(reopened.layer_styles.get(&layer), Some(&style));
        }
    }
}
