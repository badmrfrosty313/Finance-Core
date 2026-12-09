//! Application settings: a fixed allow-list of keys with validated values.

use std::collections::BTreeMap;

use rusqlite::{params, Connection};

use crate::audit::{self, NewEvent};
use crate::db;
use crate::error::{AppError, AppResult};

struct SettingSpec {
    key: &'static str,
    default: &'static str,
    validate: fn(&str) -> bool,
}

const SPECS: &[SettingSpec] = &[
    SettingSpec {
        key: "theme",
        default: "system",
        validate: |v| matches!(v, "light" | "dark" | "system"),
    },
    SettingSpec {
        key: "sidebar_collapsed",
        default: "false",
        validate: |v| matches!(v, "true" | "false"),
    },
    SettingSpec {
        key: "selected_organization_id",
        default: "",
        validate: |v| v.is_empty() || (v.len() <= 18 && v.parse::<i64>().is_ok_and(|n| n > 0)),
    },
];

pub fn get_all(conn: &Connection) -> AppResult<BTreeMap<String, String>> {
    let mut values: BTreeMap<String, String> = SPECS
        .iter()
        .map(|s| (s.key.to_owned(), s.default.to_owned()))
        .collect();
    let mut stmt = conn.prepare("SELECT key, value FROM app_settings")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (key, value) = row?;
        // Ignore unknown or invalid stored values; the defaults stand.
        if SPECS.iter().any(|s| s.key == key && (s.validate)(&value)) {
            values.insert(key, value);
        }
    }
    Ok(values)
}

/// Save a setting and its audit event in one transaction: both or neither.
pub fn update(conn: &mut Connection, key: &str, value: &str) -> AppResult<()> {
    let spec = SPECS
        .iter()
        .find(|s| s.key == key)
        .ok_or_else(|| AppError::validation(format!("unknown setting '{key}'")))?;
    if !(spec.validate)(value) {
        return Err(AppError::validation(format!(
            "invalid value for setting '{key}'"
        )));
    }
    let tx = conn.transaction()?;
    let now = db::now(&tx)?;
    tx.execute(
        "INSERT INTO app_settings (key, value, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        params![key, value, now],
    )?;
    audit::record(
        &tx,
        NewEvent {
            organization_id: None,
            actor: audit::LOCAL_USER,
            action: "settings.updated",
            entity_type: Some("app_setting"),
            entity_id: None,
            detail: serde_json::json!({ "key": key, "value": value }),
        },
    )?;
    tx.commit()?;
    Ok(())
}
