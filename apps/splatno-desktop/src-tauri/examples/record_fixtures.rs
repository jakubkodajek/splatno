//! Records what the read-only commands return for a database, as JSON, so
//! the frontend can be shown in a plain browser with Tauri's IPC mocks
//! (`scripts/screenshots.mjs`). Each entry calls the same core function as
//! the command in `src/commands/`.
//!
//! ```sh
//! cargo run -p splatno-desktop --example demo_db -- /tmp/demo.db
//! cargo run -p splatno-desktop --example record_fixtures -- /tmp/demo.db fixtures.json
//! ```

use std::collections::BTreeMap;
use std::path::PathBuf;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};
use splatno_core::Database;
use splatno_core::db::invoices::{InvoiceFilter, MAX_PAGE_SIZE};
use splatno_core::domain::language::Language;
use splatno_core::service::{designs, documents, overview, queries};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let db_path = PathBuf::from(args.next().ok_or("usage: record_fixtures DB OUT.json")?);
    let out = PathBuf::from(args.next().ok_or("usage: record_fixtures DB OUT.json")?);
    let today = chrono::Local::now().date_naive();
    let mut db = Database::open(&db_path)?;

    let mut f: BTreeMap<String, Value> = BTreeMap::new();
    f.insert(
        "app_info".into(),
        json!({ "version": env!("CARGO_PKG_VERSION"), "db_path": db_path.display().to_string(),
                "db_error": null, "today": today }),
    );
    f.insert(
        "get_dashboard".into(),
        serde_json::to_value(overview::dashboard(&mut db, today)?)?,
    );
    f.insert(
        "payment_alerts".into(),
        serde_json::to_value(overview::payment_alerts(&mut db, today)?)?,
    );
    let all = InvoiceFilter {
        status: None,
        contact_id: None,
        issued_from: None,
        issued_to: None,
        limit: MAX_PAGE_SIZE,
        offset: 0,
    };
    let rows = queries::invoice_summaries(&mut db, &all, today)?;
    f.insert("list_invoices".into(), serde_json::to_value(&rows)?);
    for row in &rows {
        let id = row.id;
        f.insert(
            format!("get_invoice:{id}"),
            serde_json::to_value(queries::invoice_detail(&mut db, id, today)?)?,
        );
        if row.number.is_none() {
            let pages: Vec<String> = documents::render_preview_png(&mut db, id, today, 2.0)?
                .iter()
                .map(|png| format!("data:image/png;base64,{}", BASE64.encode(png)))
                .collect();
            f.insert(format!("render_preview:{id}"), json!(pages));
        } else {
            f.insert(
                format!("email_text:{id}"),
                serde_json::to_value(documents::email_text(&mut db, id)?)?,
            );
            if row.overdue {
                f.insert(
                    format!("reminder_text:{id}"),
                    serde_json::to_value(documents::reminder_text(&mut db, id, today)?)?,
                );
            }
        }
    }
    let contacts = queries::search_contacts(&mut db, "", 100)?;
    for c in &contacts {
        f.insert(format!("get_contact:{}", c.id), serde_json::to_value(c)?);
    }
    f.insert("list_contacts".into(), serde_json::to_value(&contacts)?);
    f.insert(
        "list_approvals".into(),
        serde_json::to_value(queries::pending_approvals(&mut db, today)?)?,
    );
    f.insert(
        "get_settings".into(),
        serde_json::to_value(queries::settings(&mut db)?)?,
    );

    let design_list = designs::list_designs(&mut db)?;
    let ids: Vec<Option<i64>> = std::iter::once(None)
        .chain(design_list.iter().map(|d| Some(d.id)))
        .collect();
    for id in ids {
        let key = id.map_or_else(|| "null".to_owned(), |id| id.to_string());
        let pages: Vec<String> = designs::preview_design_png(&mut db, id, Language::Czech, 1.5)?
            .iter()
            .map(|png| format!("data:image/png;base64,{}", BASE64.encode(png)))
            .collect();
        f.insert(format!("preview_design:{key}"), json!(pages));
        f.insert(
            format!("design_file:{key}"),
            json!(designs::design_file(&mut db, id)?),
        );
    }
    f.insert("list_designs".into(), serde_json::to_value(&design_list)?);

    std::fs::write(&out, serde_json::to_vec_pretty(&f)?)?;
    eprintln!("{} fixtures written to {}", f.len(), out.display());
    Ok(())
}
