//! Schema generation and drift-detection test.
//!
//! Generates JSON Schema from the Rust `IngestRequest` / `IngestResponse` types
//! and verifies it matches the committed `protocol/schemas/v1/` files.
//!
//! To update committed schemas after a struct change:
//!   WRITE_SCHEMAS=1 cargo test -p bicameral-gateway --test schema_gen

use schemars::schema_for;

use bicameral_gateway::routes::{IngestRequest, IngestResponse};

fn schema_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../protocol/schemas/v1")
}

fn assert_or_write(filename: &str, fresh: &str) {
    let path = schema_dir().join(filename);
    if std::env::var("WRITE_SCHEMAS").is_ok() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("{}\n", fresh.trim())).unwrap();
        eprintln!("wrote {}", path.display());
        return;
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "{} not found — run `WRITE_SCHEMAS=1 cargo test -p bicameral-gateway --test schema_gen`",
            path.display()
        )
    });
    assert_eq!(
        committed.trim(),
        fresh.trim(),
        "{filename} is stale — run `WRITE_SCHEMAS=1 cargo test -p bicameral-gateway --test schema_gen`"
    );
}

#[test]
fn ingest_request_schema_matches_committed() {
    let schema = schema_for!(IngestRequest);
    let json = serde_json::to_string_pretty(&schema).unwrap();
    assert_or_write("ingest-request.schema.json", &json);
}

#[test]
fn ingest_response_schema_matches_committed() {
    let schema = schema_for!(IngestResponse);
    let json = serde_json::to_string_pretty(&schema).unwrap();
    assert_or_write("ingest-response.schema.json", &json);
}
