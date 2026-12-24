//! Explicit sidecar cleanup. Match expanded XML names, never prefix spellings.
use super::*;
use std::{collections::BTreeMap, ops::Range};

const EXT: &str = "http://iptc.org/std/Iptc4xmpExt/2008-02-29/";
const AUX: &str = "http://ns.adobe.com/exif/1.0/aux/";
const EXIF_EX: &str = "http://cipa.jp/exif/1.0/";

fn sensitive(ns: Option<&str>, key: &str, personal: bool) -> bool {
    let Some(ns) = ns else { return false };
    if matches!(ns, EXIF | EXIF_EX | EXT) && key.starts_with("GPS") {
        return true;
    }
    if match ns {
        PS => matches!(key, "City" | "State" | "Country"),
        IPTC => matches!(key, "Location" | "CountryCode"),
        EXT => matches!(
            key,
            "LocationCreated"
                | "LocationShown"
                | "Sublocation"
                | "City"
                | "ProvinceState"
                | "CountryName"
                | "CountryCode"
                | "WorldRegion"
                | "LocationName"
                | "LocationId"
        ),
        DC => matches!(key, "coverage" | "spatial"),
        _ => false,
    } {
        return true;
    }
    personal
        && match ns {
            EXIF | EXIF_EX | AUX => matches!(
                key,
                "SerialNumber"
                    | "LensSerialNumber"
                    | "BodySerialNumber"
                    | "CameraOwnerName"
                    | "OwnerName"
                    | "ImageUniqueID"
            ),
            IPTC => matches!(
                key,
                "CreatorContactInfo"
                    | "CiAdrExtadr"
                    | "CiAdrCity"
                    | "CiAdrRegion"
                    | "CiAdrPcode"
                    | "CiAdrCtry"
                    | "CiTelWork"
                    | "CiEmailWork"
                    | "CiUrlWork"
            ),
            EXT => matches!(
                key,
                "PersonInImage" | "PersonInImageWDetails" | "ImageCreator" | "CopyrightOwner"
            ),
            DC => matches!(
                key,
                "title"
                    | "description"
                    | "creator"
                    | "contributor"
                    | "publisher"
                    | "rights"
                    | "subject"
            ),
            PS => matches!(
                key,
                "Credit"
                    | "AuthorsPosition"
                    | "CaptionWriter"
                    | "Source"
                    | "Headline"
                    | "Instructions"
                    | "TransmissionReference"
            ),
            "http://ns.adobe.com/tiff/1.0/" => {
                matches!(key, "Artist" | "Copyright" | "ImageDescription")
            }
            "http://ns.adobe.com/xap/1.0/rights/" => {
                matches!(key, "Owner" | "WebStatement" | "UsageTerms")
            }
            "http://ns.adobe.com/lightroom/1.0/" => key == "hierarchicalSubject",
            "http://www.metadataworkinggroup.com/schemas/regions/" => key == "Regions",
            _ => false,
        }
}

fn removals(packet: &str, personal: bool) -> Result<Vec<(Range<usize>, String)>> {
    let doc = xml(packet)?;
    if !crate::xmp::writable_subject(&doc) || doc.descendants()
        .filter(|n| crate::xmp::photo_description(*n))
        .any(|n| n.attribute((RDF, "about")).is_some_and(|s| !s.is_empty())) {
        // A named subject itself may carry identifying information. Removing it
        // changes the RDF resource; leaving it would undermine privacy cleanup.
        return Err("Cannot safely clean XMP with a named or ambiguous RDF subject.".into());
    }
    if doc
        .descendants()
        .filter(|n| n.has_tag_name((RDF, "RDF")))
        .count()
        != 1
    {
        return Err("Expected one RDF packet for privacy review.".into());
    }
    let rdf = doc.descendants().find(|n| n.has_tag_name((RDF, "RDF"))).unwrap();
    if !crate::xmp::supported_rdf(rdf) || rdf.children().any(|n| n.is_element() && !crate::xmp::photo_description(n)) || doc.descendants().any(|n| {
        n.is_element() && !crate::xmp::photo_description(n)
            && ["about", "ID", "nodeID"].iter().any(|a| n.attribute((RDF, *a)).is_some())
    }) {
        return Err("Cannot safely clean unsupported RDF resources.".into());
    }
    let mut ranges = Vec::new();
    let mut skip_to = 0;
    for node in doc.descendants().filter(|n| n.is_element()) {
        if node.range().start < skip_to {
            continue;
        }
        let tag = node.tag_name();
        if sensitive(tag.namespace(), tag.name(), personal) {
            // Removing a compound property already covers all of its children.
            ranges.push((node.range(), tag.name().to_owned()));
            skip_to = node.range().end;
            continue;
        }
        for attr in node.attributes() {
            if sensitive(attr.namespace(), attr.name(), personal) {
                ranges.push((attr.range(), attr.name().to_owned()));
            }
        }
    }
    Ok(ranges)
}

#[test]
fn privacy_rejects_named_and_unsupported_resources() {
    let named = r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:exif="http://ns.adobe.com/exif/1.0/"><rdf:Description rdf:about="other" exif:GPSLatitude="1"/></rdf:RDF>"#;
    assert!(removals(named, false).is_err());
    let nested = named.replace("<rdf:RDF ", "<outer><rdf:RDF ").replace("</rdf:RDF>", "</rdf:RDF></outer>").replace("rdf:about=\"other\"", "rdf:about=\"\"");
    assert!(removals(&nested, false).is_err());
    let typed = named.replace("rdf:Description", "exif:Photo").replace("rdf:about=\"other\"", "rdf:about=\"\"");
    assert!(removals(&typed, false).is_err());
    assert!(!removals(&named.replace("rdf:about=\"other\"", "rdf:about=\"\""), false).unwrap().is_empty());
}

pub(super) fn clean(
    file: PathBuf,
    id: PhotoId,
    before: Packet,
    personal: bool,
) -> Result<Option<Plan>> {
    let ranges = removals(before.data(), personal)?;
    if ranges.is_empty() {
        return Ok(None);
    }
    let mut counts = BTreeMap::new();
    let mut after = String::with_capacity(before.data().len());
    let mut at = 0;
    for (range, name) in ranges {
        after.push_str(
            before
                .data()
                .get(at..range.start)
                .ok_or("Overlapping XMP fields")?,
        );
        at = range.end;
        *counts.entry(name).or_insert(0usize) += 1;
    }
    after.push_str(&before.data()[at..]);
    if !removals(&after, personal)?.is_empty() {
        return Err("Unable to verify removal of sensitive fields.".into());
    }
    // Keep private values out of the review text.
    let mut diff =
        vec!["Privacy cleanup • local metadata and original photo unchanged".to_string()];
    if before.base.is_some() {
        diff.push("Creates a separate sidecar. The shared XMP retains private fields.".into());
    }
    for (name, count) in counts {
        diff.push(format!("Remove {name} × {count}"));
    }
    Ok(Some(Plan {
        file,
        id,
        before,
        after,
        diff,
        recipe: None,
        compatibility: None,
        recipe_watch: false,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example() -> String {
        format!(
            r#"<rdf:RDF xmlns:rdf="{RDF}" xmlns:geo="{EXIF}" xmlns:p="{PS}"
            xmlns:i="{IPTC}" xmlns:e="{EXT}" xmlns:a="{AUX}" xmlns:d="{DC}"
            xmlns:mine="urn:unrelated" xmlns:x="{XMP}">
            <rdf:Description rdf:about="" geo:GPSLatitude="50,0N" geo:GPSAltitude="19/1" p:City="HiddenTown"
                mine:City="KeepCustom" x:Rating="4" a:SerialNumber="ABC123">
                <geo:GPSLongitude>4,0E</geo:GPSLongitude>
                <i:CreatorContactInfo rdf:parseType="Resource"><i:CiEmailWork>me@example.org</i:CiEmailWork></i:CreatorContactInfo>
                <d:subject><rdf:Bag><rdf:li>Family</rdf:li></rdf:Bag></d:subject>
                <e:LocationShown><rdf:Bag><rdf:li rdf:parseType="Resource"><e:City>HiddenTown</e:City></rdf:li></rdf:Bag></e:LocationShown>
            </rdf:Description>
            <rdf:Description rdf:about="" geo:GPSLatitude="50,0N" geo:GPSDestLongitude="3,0E"/>
        </rdf:RDF>"#
        )
    }

    #[test]
    fn explicit_cleanup_handles_nested_properties_and_preserves_unrelated_fields() {
        let packet = |base| Packet {
            path: "one.jpg.xmp".into(),
            old: None,
            base: Some(base),
            adobe: false,
        };
        let plan = clean(
            "one.jpg".into(),
            Default::default(),
            packet(example()),
            true,
        )
        .unwrap()
        .unwrap();
        for secret in [
            "HiddenTown",
            "50,0N",
            "4,0E",
            "ABC123",
            "me@example.org",
            "Family",
            "GPSAltitude",
            "GPSDestLongitude",
        ] {
            assert!(!plan.after.contains(secret));
        }
        assert!(plan.after.contains("KeepCustom"));
        assert!(plan.after.contains("Rating=\"4\""));
        let diff = plan.diff.join(" ");
        assert!(diff.contains("GPSLatitude × 2") && diff.contains("shared XMP"));
        assert!(!diff.contains("HiddenTown") && !diff.contains("ABC123"));
        assert!(
            clean(
                "one.jpg".into(),
                Default::default(),
                packet(plan.after),
                true
            )
            .unwrap()
            .is_none()
        );
        assert!(removals("<broken/>", true).is_err());
    }

    #[test]
    fn zone_excludes_precise_pins_and_preserves_non_location_fields() {
        let root = std::env::temp_dir().join(format!(
            "grain-zone-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let file = root.join("private.jpg");
        fs::write(&file, b"original").unwrap();
        let side = suffix(&file, ".xmp");
        fs::write(&side, example()).unwrap();
        let points = vec![(file.clone(), safe_id(&file).unwrap(), GpsEdit::Private)];
        let plan = gps_plan(points.clone()).unwrap();
        assert_eq!(fs::read_to_string(&side).unwrap(), example());
        fs::write(&side, format!("{} ", example())).unwrap();
        assert!(plan.write().is_err());
        gps_plan(points).unwrap().write().unwrap();
        let cleaned = fs::read_to_string(&side).unwrap();
        assert!(!cleaned.contains("GPS") && !cleaned.contains("HiddenTown"));
        assert!(cleaned.contains("Family") && cleaned.contains("ABC123"));
        assert_eq!(fs::read(&file).unwrap(), b"original");
        let backup = fs::read_dir(&root)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().is_some_and(|ext| ext == "bak"))
            .unwrap();
        assert_eq!(
            fs::read_to_string(&backup).unwrap(),
            format!("{} ", example())
        );
        for p in [file, side, backup] {
            fs::remove_file(p).unwrap();
        }
        fs::remove_dir(root).unwrap();
    }
}
