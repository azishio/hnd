//! Optional offline validation against the upstream containerlab 0.83.0 schema.
use std::path::Path;

use anyhow::{Result, ensure};
use hnd::source::Document;

const SCHEMA_SHA256: &str = "9e47d1ade0422dfb14671715a91805fbc88c282f81e4f719a7df139c5984d536";

pub(super) fn check(path: &Path) -> Result<()> {
    let input = Document::read(path)?;
    ensure!(
        input.sha256() == SCHEMA_SHA256,
        "expected containerlab 0.83.0 schema"
    );
    let schema = input.json()?;
    let validator = jsonschema::draft7::options()
        .should_validate_formats(true)
        .build(&schema)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../lab/out");
    for case in ["before", "after"] {
        let file = Document::read(&root.join(case).join("lab.clab.yml"))?;
        let mut doc = file.json()?;
        validator
            .validate(&doc)
            .map_err(|e| anyhow::anyhow!("{case}: {e}"))?;
        if let Some(object) = doc.as_object_mut() {
            object.remove("name");
        }
        ensure!(
            !validator.is_valid(&doc),
            "invalid control accepted for {case}"
        );
        println!("{case} OK {}", file.sha256());
    }
    Ok(())
}
