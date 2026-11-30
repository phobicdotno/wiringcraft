//! Heat in a cabinet: how much power the devices on each mounting plate give off, from their
//! parts' power loss, to size the cabinet's cooling.

use std::collections::BTreeMap;

use crate::panel::PanelItem;
use crate::part::Part;
use crate::project::Project;
use crate::tag::DeviceTag;

/// The names of the property that gives a part's power loss (W), compared without case and
/// without a ` W` after them.
const LOSS_KEYS: [&str; 8] = [
    "power loss",
    "power dissipation",
    "heat dissipation",
    "verlustleistung",
    "effekttap",
    "varmetap",
    "varmeavgivelse",
    "pv",
];

/// Most power one part is taken to give off (W): a larger number is more likely a slip.
const MAX_LOSS: f64 = 100_000.0;

/// A part's power loss in watts: its `Power loss` property (also `Power dissipation`, `Heat
/// dissipation`, `Verlustleistung`, `Effekttap`, `Varmetap`, `Pv`, with or without ` W`), the
/// first with a number from 0 up to 100 kW. The number may be followed by `W`, `kW` or `mW`
/// (or nothing, taken as W); another unit is not read.
pub fn power_loss(part: &Part) -> Option<f64> {
    part.properties
        .iter()
        .filter(|(k, _)| {
            let k = k.trim().to_lowercase();
            LOSS_KEYS.contains(&k.strip_suffix(" w").unwrap_or(&k).trim_end())
        })
        .find_map(|(_, v)| watts(v).filter(|w| *w >= 0.0 && *w <= MAX_LOSS))
}

/// A value like `2,5 W`, `1.5 kW`, `300 mW` or `12` in watts.
fn watts(v: &str) -> Option<f64> {
    let v = v.trim();
    let number = crate::panel::leading_number(v)?;
    let unit = v
        .trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ',')
        .trim();
    let scale = match unit.to_lowercase().as_str() {
        "" | "w" | "watt" | "watts" => 1.0,
        "kw" => 1000.0,
        "mw" if unit.starts_with('m') => 0.001,
        _ => return None,
    };
    Some(number * scale)
}

/// The power one device on a plate gives off.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceHeat {
    pub tag: DeviceTag,
    /// Its main part's and accessories' power loss (accessories times their count), in W.
    pub watts: f64,
    /// Whether no part of it says its power loss (none, or none read): then `watts` is 0 and
    /// the total is too low by its share.
    pub unknown: bool,
}

/// The power the devices on one plate give off.
#[derive(Debug, Clone, PartialEq)]
pub struct PanelHeat {
    /// The panel's id.
    pub panel: String,
    /// Its devices, in the order they sit in the layout.
    pub devices: Vec<DeviceHeat>,
}

impl PanelHeat {
    /// All its devices give off together, in W.
    pub fn total(&self) -> f64 {
        self.devices.iter().map(|d| d.watts).sum()
    }

    /// How many of its devices have no power loss.
    pub fn unknown(&self) -> usize {
        self.devices.iter().filter(|d| d.unknown).count()
    }
}

/// The power each device on the panels gives off (with `only`, that panel's), from `parts`
/// ([`power_loss`]): the device's parts as [`crate::project::Device::all_parts`] counts them,
/// its main part as many times as `terminals` says for its tag (a terminal strip whose
/// terminals are drawn with only its tag, one main part per terminal, as the parts list counts
/// them), else once. A device counts once on each plate it is on. A device whose parts give
/// no power loss is listed as unknown, with 0 W.
pub fn panel_heat(
    project: &Project,
    parts: &BTreeMap<String, Part>,
    only: Option<&str>,
    terminals: &BTreeMap<DeviceTag, u32>,
) -> Vec<PanelHeat> {
    project
        .panels
        .iter()
        .filter(|p| only.is_none_or(|id| p.id == id))
        .map(|panel| plate_heat(project, parts, panel, terminals))
        .collect()
}

/// The power the devices on `panel` give off, as [`panel_heat`] counts it, for a layout that
/// need not be among the project's (one being edited, say).
pub fn plate_heat(
    project: &Project,
    parts: &BTreeMap<String, Part>,
    panel: &crate::panel::Panel,
    terminals: &BTreeMap<DeviceTag, u32>,
) -> PanelHeat {
    let mut seen = Vec::new();
    let devices = panel
        .items
        .iter()
        .filter_map(|item| match item {
            PanelItem::Device { tag, .. } if !seen.contains(&tag) => {
                seen.push(tag);
                Some(device_heat(project, parts, tag, terminals.get(tag).copied()))
            }
            _ => None,
        })
        .collect();
    PanelHeat {
        panel: panel.id.clone(),
        devices,
    }
}

/// The heat transfer coefficient of painted sheet steel, W/(m²·K): how many watts each square
/// metre of enclosure wall gives off for each kelvin it is warmer inside than outside.
pub const STEEL_K: f64 = 5.5;

/// The temperature rise (K) above which a closed enclosure counts as too warm: 20 K over the
/// usual 35 °C room gives 55 °C inside, what most devices are rated for.
pub const MAX_RISE: f64 = 20.0;

/// The effective cooling surface (m²) of a free-standing enclosure `width` x `height` x
/// `depth` mm with every side open to the air: `1.8·H·(W + D) + 1.4·W·D` with the sizes in m
/// (the formula IEC TR 60890 gives for a single free-standing enclosure). `None` unless all
/// three sizes are above 0.
pub fn enclosure_surface(width: f64, height: f64, depth: f64) -> Option<f64> {
    if !(width.is_finite() && height.is_finite() && depth.is_finite()) || width <= 0.0 || height <= 0.0 || depth <= 0.0
    {
        return None;
    }
    let (w, h, d) = (width / 1000.0, height / 1000.0, depth / 1000.0);
    Some(1.8 * h * (w + d) + 1.4 * w * d)
}

/// How much warmer (K) it gets inside than outside a closed enclosure with `surface` m² of
/// effective cooling surface ([`enclosure_surface`]) and `k` W/(m²·K) ([`STEEL_K`]) when
/// `watts` are given off inside, without fans: `watts / (k · surface)`. `None` for a surface
/// or `k` not above 0.
pub fn temperature_rise(watts: f64, surface: f64, k: f64) -> Option<f64> {
    (surface > 0.0 && k > 0.0 && surface.is_finite() && k.is_finite()).then(|| watts / (k * surface))
}

/// How much air (m³/h) a filter fan must blow through an enclosure with `surface` m² of
/// effective cooling surface and `k` W/(m²·K) to keep it no more than `rise` K warmer inside
/// than outside when `watts` are given off inside: `3.1 · (watts − k · surface · rise) / rise`,
/// 3.1 m³·K/(W·h) being what air carries off at sea level; 0 when the walls give off enough on
/// their own. `None` for a surface, `k` or rise not above 0.
pub fn fan_airflow(watts: f64, surface: f64, k: f64, rise: f64) -> Option<f64> {
    let walls = temperature_rise(1.0, surface, k).map(|per_watt| rise / per_watt)?;
    (rise > 0.0 && rise.is_finite()).then(|| (3.1 * (watts - walls) / rise).max(0.0))
}

/// `m3h` rounded up to 0.1, as a fan's airflow is shown, so a fan that is needed is never shown
/// as 0 m³/h.
pub fn airflow_shown(m3h: f64) -> f64 {
    (m3h * 10.0).ceil() / 10.0
}

fn device_heat(
    project: &Project,
    parts: &BTreeMap<String, Part>,
    tag: &DeviceTag,
    terminals: Option<u32>,
) -> DeviceHeat {
    // The terminal count goes to the main part only while `all_parts` still starts with it (a
    // blank main part id is left out there).
    let mut all = project
        .devices
        .get(tag)
        .map(|d| (d.part.as_deref().is_some_and(|p| !p.trim().is_empty()), d.all_parts()))
        .unwrap_or_default();
    if let (true, Some(main), Some(n)) = (all.0, all.1.first_mut(), terminals) {
        main.1 = n.max(1);
    }
    let mut watts = 0.0;
    let mut known = false;
    for (id, qty) in all.1 {
        if let Some(w) = parts.get(id).and_then(power_loss) {
            watts += w * f64::from(qty);
            known = true;
        }
    }
    DeviceHeat {
        tag: tag.clone(),
        watts,
        unknown: !known,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Point;
    use crate::panel::Panel;
    use crate::project::{Device, DevicePart};

    fn part(id: &str, key: &str, value: &str) -> (String, Part) {
        let mut p = Part {
            id: id.into(),
            ..Default::default()
        };
        if !key.is_empty() {
            p.properties.insert(key.into(), value.into());
        }
        (id.into(), p)
    }

    #[test]
    fn a_part_s_power_loss_is_read_from_its_properties() {
        assert_eq!(power_loss(&part("a", "Power loss", "2,5 W").1), Some(2.5));
        assert_eq!(power_loss(&part("a", "Verlustleistung", "12").1), Some(12.0));
        assert_eq!(power_loss(&part("a", " PV ", "0 W").1), Some(0.0));
        assert_eq!(power_loss(&part("a", "Power loss", "about").1), None);
        assert_eq!(power_loss(&part("a", "Power loss", "200000").1), None);
        // Other units are converted, or not read.
        assert_eq!(power_loss(&part("a", "Power loss", "1.5 kW").1), Some(1500.0));
        assert_eq!(power_loss(&part("a", "Power loss", "500 mW").1), Some(0.5));
        assert_eq!(power_loss(&part("a", "Power loss", "3 watts").1), Some(3.0));
        assert_eq!(power_loss(&part("a", "Power loss", "1.5 kVA").1), None);
        assert_eq!(power_loss(&part("a", "Power loss", "2 MW").1), None);
        assert_eq!(power_loss(&part("a", "Weight", "3").1), None);
        // Every name is read with ` W` after it too.
        for key in LOSS_KEYS {
            assert_eq!(power_loss(&part("a", &format!("{key} W"), "4").1), Some(4.0), "{key}");
        }
    }

    #[test]
    fn a_fan_carries_off_what_the_walls_do_not() {
        // 300 W in 0.444 m² of steel kept at 20 K: the walls give off 48.84 W, the fan the
        // other 251.16 W, 3.1 x 251.16 / 20 = 38.93 m³/h.
        let v = fan_airflow(300.0, 0.444, STEEL_K, 20.0).unwrap_or_default();
        assert!((v - 38.93).abs() < 0.01, "{v}");
        assert_eq!(fan_airflow(40.0, 0.444, STEEL_K, 20.0), Some(0.0));
        // Shown rounded up to 0.1, so a fan that is needed is never shown as 0.
        assert_eq!(airflow_shown(0.0248), 0.1);
        assert_eq!(airflow_shown(2.015), 2.1);
        assert_eq!(airflow_shown(0.0), 0.0);
        assert_eq!(fan_airflow(300.0, 0.0, STEEL_K, 20.0), None);
        assert_eq!(fan_airflow(300.0, 0.444, STEEL_K, 0.0), None);
        assert_eq!(fan_airflow(300.0, 0.444, 0.0, 20.0), None);
    }

    #[test]
    fn an_enclosure_warms_by_its_power_loss_over_its_surface() {
        // 600 x 800 x 250 mm: 1.8 x 0.8 x 0.85 + 1.4 x 0.6 x 0.25 = 1.224 + 0.21 m².
        let a = enclosure_surface(600.0, 800.0, 250.0).unwrap_or_default();
        assert!((a - 1.434).abs() < 1e-9, "{a}");
        let rise = temperature_rise(100.0, a, STEEL_K).unwrap_or_default();
        assert!((rise - 100.0 / (5.5 * 1.434)).abs() < 1e-9, "{rise}");
        assert_eq!(enclosure_surface(600.0, 0.0, 250.0), None);
        assert_eq!(enclosure_surface(f64::NAN, 800.0, 250.0), None);
        assert_eq!(temperature_rise(100.0, a, 0.0), None);
        assert_eq!(temperature_rise(100.0, 0.0, STEEL_K), None);
    }

    #[test]
    fn each_plate_adds_up_its_devices_power_loss() -> crate::Result<()> {
        let tag = DeviceTag::parse;
        let parts = BTreeMap::from([
            part("psu", "Power loss", "18 W"),
            part("contactor", "Power dissipation", "2.2"),
            part("aux", "Power loss", "0.5"),
            part("terminal", "", ""),
        ]);
        let mut p = Project::new("x");
        let device = |part: &str, accessories: Vec<DevicePart>| Device {
            part: Some(part.into()),
            accessories,
            ..Default::default()
        };
        p.devices.insert(tag("-T1")?, device("psu", Vec::new()));
        p.devices.insert(
            tag("-Q1")?,
            device(
                "contactor",
                vec![
                    DevicePart {
                        part: "aux".into(),
                        qty: 2,
                    },
                    // A hand-edited 0 counts once, as in the parts list.
                    DevicePart {
                        part: "aux".into(),
                        qty: 0,
                    },
                ],
            ),
        );
        p.devices.insert(tag("-X1")?, device("terminal", Vec::new()));
        let mut panel = Panel::new("main", "Main", 600.0, 800.0);
        for (n, t) in ["-T1", "-Q1", "-X1", "-K9"].into_iter().enumerate() {
            panel
                .place_device(
                    tag(t)?,
                    Point::new(50.0 * n as f64, 100.0),
                    (40.0, 80.0),
                    Default::default(),
                )
                .map_err(crate::Error::Invalid)?;
        }
        p.panels.push(panel);
        p.panels.push(Panel::new("door", "Door", 600.0, 800.0));
        let heat = panel_heat(&p, &parts, None, &BTreeMap::new());
        let [main, door] = &heat[..] else {
            unreachable!("two panels")
        };
        assert_eq!(main.devices.len(), 4);
        // 18 + 2.2 + 3 x 0.5.
        assert!((main.total() - 21.7).abs() < 1e-9, "{}", main.total());
        assert_eq!(main.devices[1].watts, 3.7);
        // -X1's part says nothing, and -K9 is no device of the project.
        assert_eq!(main.unknown(), 2);
        assert!(main.devices[2].unknown && main.devices[3].unknown);
        assert_eq!((door.total(), door.unknown()), (0.0, 0));
        assert_eq!(panel_heat(&p, &parts, Some("door"), &BTreeMap::new()).len(), 1);
        assert!(panel_heat(&p, &parts, Some("other"), &BTreeMap::new()).is_empty());
        // A strip whose ten terminals are drawn with only its tag has its part ten times; the
        // accessories stay as they are.
        let strips = BTreeMap::from([(tag("-Q1")?, 10)]);
        let heat = panel_heat(&p, &parts, Some("main"), &strips);
        assert_eq!(heat[0].devices[1].watts, 23.5);
        // With a blank main part the count does not go to the first accessory.
        if let Some(d) = p.devices.get_mut(&tag("-Q1")?) {
            d.part = Some(" ".into());
        }
        let heat = panel_heat(&p, &parts, Some("main"), &strips);
        assert_eq!(heat[0].devices[1].watts, 1.5);
        Ok(())
    }
}
