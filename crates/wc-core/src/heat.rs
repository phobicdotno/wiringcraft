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
/// first with a number from 0 up to 100 kW.
pub fn power_loss(part: &Part) -> Option<f64> {
    part.properties
        .iter()
        .filter(|(k, _)| {
            let k = k.trim().to_lowercase();
            LOSS_KEYS.contains(&k.strip_suffix(" w").unwrap_or(&k).trim_end())
        })
        .find_map(|(_, v)| crate::panel::leading_number(v).filter(|w| *w >= 0.0 && *w <= MAX_LOSS))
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
/// ([`power_loss`]): the device's main part plus its accessories, each as many times as the
/// device needs it. A device counts once on each plate it is on. A device whose parts give no
/// power loss is listed as unknown, with 0 W.
pub fn panel_heat(project: &Project, parts: &BTreeMap<String, Part>, only: Option<&str>) -> Vec<PanelHeat> {
    project
        .panels
        .iter()
        .filter(|p| only.is_none_or(|id| p.id == id))
        .map(|panel| {
            let mut seen = Vec::new();
            let devices = panel
                .items
                .iter()
                .filter_map(|item| match item {
                    PanelItem::Device { tag, .. } if !seen.contains(&tag) => {
                        seen.push(tag);
                        Some(device_heat(project, parts, tag))
                    }
                    _ => None,
                })
                .collect();
            PanelHeat {
                panel: panel.id.clone(),
                devices,
            }
        })
        .collect()
}

fn device_heat(project: &Project, parts: &BTreeMap<String, Part>, tag: &DeviceTag) -> DeviceHeat {
    let device = project.devices.get(tag);
    let main = device.and_then(|d| d.part.as_ref()).map(|id| (id.as_str(), 1));
    let more = device
        .into_iter()
        .flat_map(|d| d.accessories.iter().map(|a| (a.part.as_str(), a.qty)));
    let mut watts = 0.0;
    let mut known = false;
    for (id, qty) in main.into_iter().chain(more) {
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
        assert_eq!(power_loss(&part("a", "Weight", "3").1), None);
        // Every name is read with ` W` after it too.
        for key in LOSS_KEYS {
            assert_eq!(power_loss(&part("a", &format!("{key} W"), "4").1), Some(4.0), "{key}");
        }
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
                vec![DevicePart {
                    part: "aux".into(),
                    qty: 2,
                }],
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
        let heat = panel_heat(&p, &parts, None);
        let [main, door] = &heat[..] else {
            unreachable!("two panels")
        };
        assert_eq!(main.devices.len(), 4);
        // 18 + 2.2 + 2 x 0.5.
        assert!((main.total() - 21.2).abs() < 1e-9, "{}", main.total());
        assert_eq!(main.devices[1].watts, 3.2);
        // -X1's part says nothing, and -K9 is no device of the project.
        assert_eq!(main.unknown(), 2);
        assert!(main.devices[2].unknown && main.devices[3].unknown);
        assert_eq!((door.total(), door.unknown()), (0.0, 0));
        assert_eq!(panel_heat(&p, &parts, Some("door")).len(), 1);
        assert!(panel_heat(&p, &parts, Some("other")).is_empty());
        Ok(())
    }
}
