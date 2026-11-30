//! Library tables of the shape other SolidWorks Electrical versions write (#1952): catalog
//! parts and cable types keyed by a uid (`cre_uid`, `car_uid`) instead of an id, circuits
//! numbered within their part, and blocks named by their file (`blo_filename`). The tables are
//! built here with made-up rows; only the column names follow that shape.
#![allow(clippy::unwrap_used)]

use super::*;
use wc_core::{Device, DeviceTag};

const UID_CATALOG: &str = "
CREATE TABLE tew_catreference (cre_reference TEXT, cre_uid BLOB, cre_elementcount INTEGER,
  cre_terminalcount INTEGER, cre_manufacturer TEXT, cre_familycode TEXT, cre_weight REAL);
CREATE TABLE tew_catelement (cae_no INTEGER, cae_cre_uid BLOB, cae_keycode TEXT, cae_blockname TEXT);
CREATE TABLE tew_catterminal (cat_no INTEGER, cat_cae_no INTEGER, cat_cre_uid BLOB, cat_txt TEXT);
INSERT INTO tew_catreference VALUES
  ('RLY-24', '{0000000A-0000-0000-0000-000000000001}', 2, 5, 'Maker A', 'F1', 0.1),
  ('MCB C10', '{0000000A-0000-0000-0000-000000000002}', 1, 2, 'Maker B', 'F2', NULL);
-- Both parts number their circuits from 1: a circuit is its part and its number.
INSERT INTO tew_catelement VALUES
  (1, '{0000000A-0000-0000-0000-000000000001}', 'K', 'Coil'),
  (2, '{0000000A-0000-0000-0000-000000000001}', 'C', 'CO'),
  (1, '{0000000A-0000-0000-0000-000000000002}', 'Q', 'Pole');
-- The relay's change-over terminals out of order; the breaker's uid in another case.
INSERT INTO tew_catterminal VALUES
  (1, 1, '{0000000A-0000-0000-0000-000000000001}', 'A1'),
  (2, 1, '{0000000A-0000-0000-0000-000000000001}', 'A2'),
  (3, 2, '{0000000A-0000-0000-0000-000000000001}', '14'),
  (1, 2, '{0000000A-0000-0000-0000-000000000001}', '11'),
  (2, 2, '{0000000A-0000-0000-0000-000000000001}', '12'),
  (1, 1, '{0000000a-0000-0000-0000-000000000002}', '1'),
  (2, 1, '{0000000a-0000-0000-0000-000000000002}', '2'),
  (1, 9, '{0000000A-0000-0000-0000-000000000002}', 'X');
";

const UID_APP_DATA: &str = "
CREATE TABLE tew_cablereference (car_uid BLOB, car_type INTEGER, car_wirecount INTEGER, car_diameter REAL,
  car_reference TEXT, car_standard TEXT, car_manufacturer TEXT);
CREATE TABLE tew_cablereferencewire (crw_no INTEGER, crw_wiretype INTEGER, crw_car_uid BLOB, crw_section REAL,
  crw_gauge TEXT, crw_group TEXT, crw_color TEXT);
CREATE TABLE tew_block (blo_id INTEGER, blo_xreftype INTEGER, blo_blocktype INTEGER, blo_filename TEXT,
  blo_reference TEXT, blo_manufacturer TEXT, blo_lib_name TEXT);
CREATE TABLE tew_blockpt (bpt_no INTEGER, bpt_blo_id INTEGER, bpt_bct_no INTEGER, bpt_dx REAL, bpt_dy REAL,
  bpt_angle REAL);
INSERT INTO tew_cablereference VALUES
  ('{0000000C-0000-0000-0000-000000000001}', 0, 3, 8.0, 'CBL-3G1', '', 'Maker C'),
  ('{0000000C-0000-0000-0000-000000000002}', 0, 2, 6.0, 'CBL-2', '', 'Maker C');
INSERT INTO tew_cablereferencewire VALUES
  (2, 0, '{0000000C-0000-0000-0000-000000000001}', 1.5, '', '', 'BU'),
  (1, 0, '{0000000C-0000-0000-0000-000000000001}', 1.5, '', '', 'BN'),
  (3, 0, '{0000000C-0000-0000-0000-000000000001}', 1.5, '', '', 'GNYE'),
  (1, 0, '{0000000C-0000-0000-0000-000000000002}', NULL, '', '', ''),
  (2, 0, '{0000000C-0000-0000-0000-000000000002}', NULL, '', '', '');
-- A coil block with two points, a frame without points.
INSERT INTO tew_block VALUES (7, 0, 1, 'coil_a', '', '', 'lib'), (8, 0, 2, 'frame_a3', '', '', 'lib');
INSERT INTO tew_blockpt VALUES (2, 7, 1, 0, -5, 0), (1, 7, 1, 0, 5, 0);
";

fn db(schema: &str) -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch(schema).unwrap();
    c
}

#[test]
fn parts_keyed_by_uid_are_read_with_their_terminals() {
    let (mut report, mut warnings) = (LibraryReport::default(), Vec::new());
    let parts = read_catalog(&db(UID_CATALOG), &mut report, &mut warnings).unwrap();
    let got: Vec<(&str, Option<&str>)> = parts
        .iter()
        .map(|p| (p.id.as_str(), p.properties.get(PROP_TERMINALS).map(String::as_str)))
        .collect();
    assert_eq!(
        got,
        [
            ("maker-a.rly-24", Some("A1 A2; 11 12 14")),
            ("maker-b.mcb-c10", Some("1 2")),
        ],
        "{warnings:?}"
    );
    assert_eq!(parts[0].properties["Weight"], "0.1");
    assert_eq!((report.parts_in, report.parts_out, report.terminals), (2, 2, 7));
    // The one terminal of a circuit the breaker does not have is said, nothing else.
    assert_eq!(
        warnings,
        ["1 catalog terminal(s) belong to no circuit of the catalog and were left out"]
    );
}

#[test]
fn cable_types_keyed_by_uid_are_read_with_their_cores() {
    let (mut report, mut warnings) = (LibraryReport::default(), Vec::new());
    let cables = read_cable_types(&db(UID_APP_DATA), &mut report, &mut warnings).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!((report.cables_in, report.cables_out), (2, 2));
    let three = &cables[1];
    assert_eq!(three.id, "maker-c.cbl-3g1");
    assert_eq!(three.properties[PROP_CORES], "3");
    assert_eq!(three.properties[PROP_CORE_COLOURS], "1 BN, 2 BU, 3 GNYE");
    assert_eq!(three.properties["Core cross-section"], "1.5");
    assert_eq!(cables[0].properties[PROP_CORES], "2");
}

#[test]
fn blocks_named_by_their_file_are_read() {
    let (mut report, mut warnings) = (LibraryReport::default(), Vec::new());
    let symbols = read_blocks(&db(UID_APP_DATA), None, &mut report, &mut warnings).unwrap();
    assert_eq!((report.blocks_in, report.blocks_out), (2, 1), "{warnings:?}");
    assert_eq!(symbols[0].id, "swe.lib.coil-a");
    assert_eq!(symbols[0].name, "coil_a");
    assert_eq!(symbols[0].source, "solidworks-electrical:block:name:coil_a");
    let pins: Vec<&str> = symbols[0].pins.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(pins, ["1", "2"]);
}

#[test]
fn devices_and_cables_get_parts_keyed_by_uid() {
    let lib = read(Some(&db(UID_CATALOG)), Some(&db(UID_APP_DATA))).unwrap();
    let device = |pn: &str, maker: &str| Device {
        part: None,
        accessories: Vec::new(),
        description: String::new(),
        properties: BTreeMap::from([
            ("PartNumber".to_owned(), pn.to_owned()),
            ("Manufacturer".to_owned(), maker.to_owned()),
        ]),
    };
    let mut built = Built::default();
    for (tag, pn, maker) in [
        ("-K1", "RLY-24", "Maker A"),
        ("-Q1", "MCB C10", "Maker B"),
        ("-W1", "CBL-3G1", "Maker C"),
        ("-F1", "UNKNOWN", "Maker A"),
    ] {
        built.devices.insert(DeviceTag::parse(tag).unwrap(), device(pn, maker));
    }
    assert_eq!(link_parts(&mut built, &lib.parts), 3);
    let part = |t: &str| built.devices[&DeviceTag::parse(t).unwrap()].part.clone();
    assert_eq!(part("-K1").as_deref(), Some("maker-a.rly-24"));
    assert_eq!(part("-Q1").as_deref(), Some("maker-b.mcb-c10"));
    assert_eq!(part("-W1").as_deref(), Some("maker-c.cbl-3g1"));
    assert_eq!(part("-F1"), None);
    let relay = built.parts.iter().find(|p| p.id == "maker-a.rly-24").unwrap();
    assert_eq!(relay.properties[PROP_TERMINALS], "A1 A2; 11 12 14");
}

#[test]
fn a_third_shape_names_the_key_columns_it_missed() {
    let c = db("
CREATE TABLE tew_catreference (cre_reference TEXT, cre_guid TEXT, cre_manufacturer TEXT);
INSERT INTO tew_catreference VALUES ('RLY-24', 'g1', 'Maker A');
CREATE TABLE tew_cablereference (car_key TEXT, car_reference TEXT, car_manufacturer TEXT);
CREATE TABLE tew_block (blo_id INTEGER, blo_title TEXT);
CREATE TABLE tew_blockpt (bpt_blo_id INTEGER, bpt_dx REAL, bpt_dy REAL);
");
    let (mut report, mut warnings) = (LibraryReport::default(), Vec::new());
    assert!(read_catalog(&c, &mut report, &mut warnings).unwrap().is_empty());
    assert!(read_cable_types(&c, &mut report, &mut warnings).unwrap().is_empty());
    assert!(read_blocks(&c, None, &mut report, &mut warnings).unwrap().is_empty());
    assert_eq!(
        warnings,
        [
            "no parts were read: tew_catreference has no cre_id or cre_uid column (its columns: cre_reference, cre_guid, cre_manufacturer)",
            "no cable types were read: tew_cablereference has no car_id or car_uid column (its columns: car_key, car_reference, car_manufacturer)",
            "no symbol blocks were read: tew_block has no blo_name column (its columns: blo_id, blo_title)",
        ]
    );

    // Circuits numbered within their part whose terminals name only the circuit: said.
    let c = db("
CREATE TABLE tew_catreference (cre_reference TEXT, cre_uid BLOB, cre_manufacturer TEXT);
CREATE TABLE tew_catelement (cae_no INTEGER, cae_cre_uid BLOB);
CREATE TABLE tew_catterminal (cat_no INTEGER, cat_cae_no INTEGER, cat_txt TEXT);
INSERT INTO tew_catreference VALUES ('RLY-24', 'u1', 'Maker A');
");
    let mut warnings = Vec::new();
    let parts = read_catalog(&c, &mut report, &mut warnings).unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!(
        warnings,
        [
            "parts come without terminals: tew_catterminal has no cat_cre_uid column (its columns: cat_no, cat_cae_no, cat_txt)"
        ]
    );
}

#[test]
fn an_empty_part_uid_joins_nothing() {
    let c = db("
CREATE TABLE tew_catreference (cre_reference TEXT, cre_uid BLOB, cre_manufacturer TEXT);
CREATE TABLE tew_catelement (cae_no INTEGER, cae_cre_uid BLOB, cae_keycode TEXT);
CREATE TABLE tew_catterminal (cat_no INTEGER, cat_cae_no INTEGER, cat_cre_uid BLOB, cat_txt TEXT);
INSERT INTO tew_catreference VALUES ('P-1', '', 'Maker A'), ('P-2', '  ', 'Maker A'),
  ('P-3', NULL, 'Maker A'), ('P-4', 'u4', 'Maker A');
INSERT INTO tew_catelement VALUES (1, '', 'K'), (1, ' ', 'Q'), (1, 'u4', 'K');
INSERT INTO tew_catterminal VALUES (1, 1, '', 'A1'), (2, 1, '  ', 'A2'), (1, 1, 'u4', '13');
");
    let (mut report, mut warnings) = (LibraryReport::default(), Vec::new());
    let parts = read_catalog(&c, &mut report, &mut warnings).unwrap();
    let got: Vec<(&str, Option<&str>)> = parts
        .iter()
        .map(|p| (p.id.as_str(), p.properties.get(PROP_TERMINALS).map(String::as_str)))
        .collect();
    // Every part is read; only the one with a uid has terminals.
    assert_eq!(
        got,
        [
            ("maker-a.p-1", None),
            ("maker-a.p-2", None),
            ("maker-a.p-3", None),
            ("maker-a.p-4", Some("13")),
        ],
        "{warnings:?}"
    );
    assert_eq!((report.parts_in, report.parts_out, report.terminals), (4, 4, 1));
    assert_eq!(
        warnings,
        [
            "2 catalog circuit(s) with an empty part uid belong to no part and were left out",
            "2 catalog terminal(s) with an empty part uid belong to no circuit and were left out",
        ]
    );
}

#[test]
fn an_empty_cable_uid_joins_nothing() {
    let c = db("
CREATE TABLE tew_cablereference (car_uid BLOB, car_reference TEXT, car_manufacturer TEXT);
CREATE TABLE tew_cablereferencewire (crw_no INTEGER, crw_car_uid BLOB, crw_color TEXT);
INSERT INTO tew_cablereference VALUES ('', 'C-1', 'Maker C'), ('  ', 'C-2', 'Maker C'), ('u3', 'C-3', 'Maker C');
INSERT INTO tew_cablereferencewire VALUES (1, '', 'BN'), (2, ' ', 'BU'), (1, 'u3', 'GY');
");
    let (mut report, mut warnings) = (LibraryReport::default(), Vec::new());
    let cables = read_cable_types(&c, &mut report, &mut warnings).unwrap();
    let got: Vec<(&str, &str)> = cables
        .iter()
        .map(|p| (p.id.as_str(), p.properties[PROP_CORES].as_str()))
        .collect();
    assert_eq!(
        got,
        [("maker-c.c-1", "0"), ("maker-c.c-2", "0"), ("maker-c.c-3", "1")],
        "{warnings:?}"
    );
    assert_eq!((report.cables_in, report.cables_out), (3, 3));
    assert_eq!(
        warnings,
        ["2 cable core(s) with an empty cable uid belong to no cable type and were left out"]
    );
}

#[test]
fn a_block_file_name_gives_the_drawing_s_stem() {
    for (file, name) in [
        ("Coil A", "Coil A"),
        ("Coil A.dwg", "Coil A"),
        (r"Block\Coil A.DWG", "Coil A"),
        ("lib/Block/Coil A.Dwg ", "Coil A"),
        ("Coil.v2.dwg", "Coil.v2"),
        ("Coil.dxf", "Coil.dxf"),
    ] {
        assert_eq!(block_file_stem(file), name, "{file}");
    }
    let c = db(r"
CREATE TABLE tew_block (blo_id INTEGER, blo_filename TEXT);
CREATE TABLE tew_blockpt (bpt_blo_id INTEGER, bpt_dx REAL, bpt_dy REAL);
INSERT INTO tew_block VALUES (1, 'Block\Coil A.DWG'), (2, 'Lamp');
INSERT INTO tew_blockpt VALUES (1, 0, 0), (2, 0, 0);
");
    let (mut report, mut warnings) = (LibraryReport::default(), Vec::new());
    let named = read_named_blocks(&c, None, &mut report, &mut warnings).unwrap();
    let names: Vec<(&str, &str)> = named.iter().map(|(n, s)| (n.as_str(), s.source.as_str())).collect();
    assert_eq!(
        names,
        [
            ("Coil A", "solidworks-electrical:block:name:Coil A"),
            ("Lamp", "solidworks-electrical:block:name:Lamp"),
        ],
        "{warnings:?}"
    );
}

#[test]
fn a_block_named_by_file_beside_another_table_s_name_column_takes_the_stem() {
    let c = db(r"
CREATE TABLE tew_block (blo_id INTEGER, blo_filename TEXT, lib_name TEXT);
CREATE TABLE tew_blockpt (bpt_blo_id INTEGER, bpt_dx REAL, bpt_dy REAL);
INSERT INTO tew_block VALUES (1, 'Block\Coil A.DWG', 'Library A');
INSERT INTO tew_blockpt VALUES (1, 0, 0);
");
    let (mut report, mut warnings) = (LibraryReport::default(), Vec::new());
    let named = read_named_blocks(&c, None, &mut report, &mut warnings).unwrap();
    let names: Vec<&str> = named.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["Coil A"], "{warnings:?}");
}

#[test]
fn uids_stored_as_blobs_join_by_their_hex() {
    // Bytes that are no UTF-8 text: only read as hex do they name a row at all. One terminal
    // names its part by that hex as text, in upper case.
    let c = db("
CREATE TABLE tew_catreference (cre_reference TEXT, cre_uid BLOB, cre_manufacturer TEXT);
CREATE TABLE tew_catelement (cae_no INTEGER, cae_cre_uid BLOB);
CREATE TABLE tew_catterminal (cat_no INTEGER, cat_cae_no INTEGER, cat_cre_uid BLOB, cat_txt TEXT);
INSERT INTO tew_catreference VALUES ('RLY-24', X'FF00AB01', 'Maker A');
INSERT INTO tew_catelement VALUES (1, X'FF00AB01');
INSERT INTO tew_catterminal VALUES (1, 1, X'FF00AB01', 'A1'), (2, 1, 'FF00AB01', 'A2');
CREATE TABLE tew_cablereference (car_uid BLOB, car_reference TEXT, car_manufacturer TEXT);
CREATE TABLE tew_cablereferencewire (crw_no INTEGER, crw_car_uid BLOB, crw_color TEXT);
INSERT INTO tew_cablereference VALUES (X'FE01', 'CBL-2', 'Maker C');
INSERT INTO tew_cablereferencewire VALUES (1, X'FE01', 'BN'), (2, X'FE01', 'BU');
");
    for (q, want) in [
        ("SELECT typeof(cre_uid) FROM tew_catreference", "blob"),
        ("SELECT typeof(cae_cre_uid) FROM tew_catelement", "blob"),
        (
            "SELECT typeof(cat_cre_uid) FROM tew_catterminal WHERE cat_no = 1",
            "blob",
        ),
        ("SELECT typeof(car_uid) FROM tew_cablereference", "blob"),
        (
            "SELECT typeof(crw_car_uid) FROM tew_cablereferencewire WHERE crw_no = 1",
            "blob",
        ),
    ] {
        assert_eq!(c.query_row(q, [], |r| r.get::<_, String>(0)).unwrap(), want, "{q}");
    }
    let (mut report, mut warnings) = (LibraryReport::default(), Vec::new());
    let parts = read_catalog(&c, &mut report, &mut warnings).unwrap();
    assert_eq!(parts.len(), 1, "{warnings:?}");
    assert_eq!(parts[0].properties[PROP_TERMINALS], "A1 A2", "{warnings:?}");
    let cables = read_cable_types(&c, &mut report, &mut warnings).unwrap();
    assert_eq!(cables[0].properties[PROP_CORE_COLOURS], "1 BN, 2 BU", "{warnings:?}");
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn terminals_keep_number_order_when_their_part_uid_is_spelled_two_ways() {
    let c = db("
CREATE TABLE tew_catreference (cre_reference TEXT, cre_uid TEXT, cre_manufacturer TEXT);
CREATE TABLE tew_catelement (cae_no INTEGER, cae_cre_uid TEXT);
CREATE TABLE tew_catterminal (cat_no INTEGER, cat_cae_no INTEGER, cat_cre_uid TEXT, cat_txt TEXT);
CREATE TABLE tew_cablereference (car_uid TEXT, car_reference TEXT, car_manufacturer TEXT);
CREATE TABLE tew_cablereferencewire (crw_no INTEGER, crw_car_uid TEXT, crw_color TEXT);
INSERT INTO tew_catreference VALUES ('RLY-24', 'u1', 'Maker A');
INSERT INTO tew_catelement VALUES (1, 'u1');
INSERT INTO tew_catterminal VALUES (2, 1, 'U1', 'A2'), (1, 1, 'u1', 'A1');
INSERT INTO tew_cablereference VALUES ('c1', 'CBL-2', 'Maker C');
INSERT INTO tew_cablereferencewire VALUES (2, 'C1', 'BU'), (1, 'c1', 'BN');
");
    let (mut report, mut warnings) = (LibraryReport::default(), Vec::new());
    let parts = read_catalog(&c, &mut report, &mut warnings).unwrap();
    assert_eq!(parts[0].properties[PROP_TERMINALS], "A1 A2", "{warnings:?}");
    let cables = read_cable_types(&c, &mut report, &mut warnings).unwrap();
    assert_eq!(cables[0].properties[PROP_CORE_COLOURS], "1 BN, 2 BU", "{warnings:?}");
}
