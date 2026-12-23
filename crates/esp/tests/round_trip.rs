#![allow(clippy::unwrap_used, clippy::panic, reason = "This is a test")]
use esp::{Error, from_xml, to_xml};

fn xml(plugin: &[u8]) -> String {
    let mut out = Vec::new();
    to_xml(plugin, &mut out).unwrap();
    String::from_utf8(out).unwrap()
}

const XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<plugin>
  <record type="TES4" id="00000000" flags="00000200" version="44">
    <data type="HEDR">9a99d93f 01000000 00080000</data>
    <text type="MAST">Skyrim.esm</text>
  </record>
  <group type="0" label="BOOK" stamp="00004f21">
    <record type="BOOK" id="01000800" stamp="00011a2b" version="44" unknown="00000003">
      <text type="EDID">MyBook</text>
      <text type="DESC">&lt;b&gt;Fire &amp; Ice&lt;/b&gt;&#13;
Next line</text>
      <text type="FULL" encoding="windows-1252">“Café”</text>
      <data type="\x00IAD"></data>
      <data type="DATA">0102</data>
    </record>
  </group>
  <group type="0" label="CELL">
    <group type="2" label="ffffffff">
      <record type="CELL" id="01000801" flags="00040000" version="44">
        <text type="EDID">Compressed</text>
        <rest>010203</rest>
      </record>
      <record type="CELL" id="01000802">
      </record>
    </group>
  </group>
</plugin>
"#;

#[test]
fn there_and_back() {
    let plugin = from_xml(XML).unwrap();
    assert!(plugin.starts_with(b"TES4\x23\0\0\0\0\x02\0\0"));
    assert_eq!(xml(&plugin), XML);

    let oblivion = XML.replace("<plugin>", "<plugin game=\"oblivion\">");
    let oblivion = oblivion
        .replace(" version=\"44\"", "")
        .replace(" unknown=\"00000003\"", "");
    let bytes = from_xml(&oblivion).unwrap();
    assert_eq!(plugin.len() - bytes.len(), 7 * 4);
    assert_eq!(xml(&bytes), oblivion);
}

/// They are compressed in parallel, and change the size of the groups around them.
#[test]
fn many_compressed_records() {
    let mut xml_in = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<plugin>\n");
    xml_in.push_str(
        "  <record type=\"TES4\" id=\"00000000\">\n    <text type=\"CNAM\">DEFAULT</text>\n  </record>\n",
    );
    for group in 0..3 {
        xml_in.push_str(
            "  <group type=\"0\" label=\"CELL\">\n    <group type=\"2\" label=\"00000001\">\n",
        );
        for record in 0..40 {
            let (flags, text) = match record % 3 {
                0 => ("", "a".repeat(record)),
                _ => (" flags=\"00040000\"", "b".repeat(record * 50)),
            };
            xml_in.push_str(&format!(
                "      <record type=\"CELL\" id=\"{group:04x}{record:04x}\"{flags}>\n        <text type=\"EDID\">{text}</text>\n      </record>\n"
            ));
        }
        xml_in.push_str("    </group>\n  </group>\n");
    }
    xml_in.push_str("</plugin>\n");
    assert_eq!(xml(&from_xml(&xml_in).unwrap()), xml_in);
}

#[test]
fn large_fields() {
    let text = "a".repeat(70_000);
    let xml_in = XML.replace("MyBook", &text);
    let plugin = from_xml(&xml_in).unwrap();
    assert!(
        plugin
            .windows(10)
            .any(|part| part == b"XXXX\x04\0\x71\x11\x01\0")
    );
    assert_eq!(xml(&plugin), xml_in);
}

#[test]
fn as_edited_by_hand() {
    let edited = "\u{feff}<!-- <a> --><plugin>\r\n<record id='1' type='TES4'><text type='CNAM'/>\r\n<data\ttype=\"HEDR\" > 01\r\n02 </data ></record ></plugin>";
    let plugin = from_xml(edited).unwrap();
    assert!(plugin.ends_with(b"CNAM\x01\0\0HEDR\x02\0\x01\x02"));
}

#[test]
fn errors() {
    for (from, to, line) in [
        ("<group type=\"2\"", "<grup type=\"2\"", 18),
        ("</record>\n  </group>", "</record>\n  </record>", 16),
        ("id=\"01000801\"", "", 19),
        ("“Café”", "鉄", 12),
        ("0102</data>", "012</data>", 14),
        ("</plugin>", "", 28),
        ("MyBook", "a & b", 9),
    ] {
        let error = from_xml(&XML.replace(from, to)).unwrap_err();
        assert!(
            matches!(error, Error::Xml { line: at, .. } if at == line),
            "{to}: {error}"
        );
    }

    let plugin = from_xml(XML).unwrap();
    for end in 0..plugin.len() {
        let _ = to_xml(plugin.get(..end).unwrap(), &mut Vec::new());
    }
    for at in 0..plugin.len() {
        let mut plugin = plugin.clone();
        if let Some(byte) = plugin.get_mut(at) {
            *byte ^= 0x81;
        }
        let _ = to_xml(&plugin, &mut Vec::new());
    }
    let error = to_xml(b"TES3", &mut Vec::new()).unwrap_err().to_string();
    assert_eq!(error, "offset 0x0: plugins of Morrowind are not supported");
}
