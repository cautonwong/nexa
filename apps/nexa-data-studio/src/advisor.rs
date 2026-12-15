//! SQLite Query Plan Index Advisor and Two-Database Schema Diff Engine.
//!
//! Uses SQLite's native `EXPLAIN QUERY PLAN` and `sqlite_master` / `PRAGMA table_info`
//! metadata to flag full-table scans, temp B-tree sorts, and cross-database schema drift
//! with actionable `CREATE INDEX` / `ALTER TABLE` hints.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::Context;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexAdviceReport {
    pub sql: String,
    pub plan_lines: Vec<String>,
    pub full_table_scans: Vec<String>,
    pub uses_temp_btree: bool,
    pub recommendations: Vec<String>,
}

/// Runs `EXPLAIN QUERY PLAN` on `sql` and emits index/sort optimization advice.
pub fn advise_query_indexes(conn: &Connection, sql: &str) -> anyhow::Result<IndexAdviceReport> {
    let trimmed = sql.trim().trim_end_matches(';');
    let explain_sql = format!("EXPLAIN QUERY PLAN {trimmed}");
    let mut stmt = conn
        .prepare(&explain_sql)
        .with_context(|| format!("failed to prepare EXPLAIN QUERY PLAN for `{trimmed}`"))?;

    let mut plan_lines = Vec::new();
    let mut full_table_scans = Vec::new();
    let mut uses_temp_btree = false;

    let rows = stmt.query_map([], |row| row.get::<_, String>(3))?;
    for detail in rows {
        let detail = detail?;
        if detail.starts_with("SCAN ") && !detail.contains("USING COVERING INDEX") && !detail.contains("USING INDEX") {
            let table = detail
                .trim_start_matches("SCAN ")
                .split_whitespace()
                .next()
                .unwrap_or("unknown")
                .to_string();
            if !full_table_scans.contains(&table) {
                full_table_scans.push(table);
            }
        }
        if detail.contains("USE TEMP B-TREE") {
            uses_temp_btree = true;
        }
        plan_lines.push(detail);
    }

    let mut recommendations = Vec::new();
    let where_cols = extract_where_columns(trimmed);
    for table in &full_table_scans {
        if let Some(cols) = where_cols.first() {
            recommendations.push(format!(
                "CREATE INDEX IF NOT EXISTS idx_{table}_{cols} ON {table}({cols});"
            ));
        } else {
            recommendations.push(format!(
                "Full table scan on `{table}` — add a selective WHERE predicate or covering index."
            ));
        }
    }
    if uses_temp_btree {
        recommendations.push(
            "Query requires a temporary B-tree for ORDER BY/GROUP BY — consider a composite index matching the sort columns."
                .into(),
        );
    }
    if recommendations.is_empty() {
        recommendations.push("Query plan is already index-backed with no temp B-tree sort.".into());
    }

    Ok(IndexAdviceReport {
        sql: trimmed.to_string(),
        plan_lines,
        full_table_scans,
        uses_temp_btree,
        recommendations,
    })
}

fn extract_where_columns(sql: &str) -> Vec<String> {
    let lower = sql.to_ascii_lowercase();
    let Some(pos) = lower.find(" where ") else {
        return Vec::new();
    };
    let after = &sql[pos + 7..];
    let stop = [" order by ", " group by ", " limit "]
        .iter()
        .filter_map(|kw| after.to_ascii_lowercase().find(kw))
        .min()
        .unwrap_or(after.len());
    let clause = &after[..stop];
    let mut cols = Vec::new();
    for token in clause.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '=') {
        if let Some((lhs, _)) = token.split_once('=') {
            let clean = lhs.trim();
            if !clean.is_empty() && clean.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                cols.push(clean.to_string());
            }
        }
    }
    // Also handle `col = ?` separated by whitespace
    if cols.is_empty() {
        let words: Vec<&str> = clause.split_whitespace().collect();
        for w in words.windows(2) {
            if w[1] == "=" || w[1].starts_with('=') {
                let clean = w[0].trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_');
                if !clean.is_empty() {
                    cols.push(clean.to_string());
                }
            }
        }
    }
    cols
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ColumnTypeChange {
    pub table: String,
    pub column: String,
    pub before_type: String,
    pub after_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SchemaDiffReport {
    pub tables_added: Vec<String>,
    pub tables_removed: Vec<String>,
    pub columns_added: Vec<String>,
    pub columns_removed: Vec<String>,
    pub columns_type_changed: Vec<ColumnTypeChange>,
    pub indexes_added: Vec<String>,
    pub indexes_removed: Vec<String>,
    pub migration_hints: Vec<String>,
}

fn introspect_tables_and_columns(
    conn: &Connection,
) -> anyhow::Result<BTreeMap<String, BTreeMap<String, String>>> {
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )?;
    let tables: Vec<String> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<Result<Vec<_>, _>>()?;

    let mut schema = BTreeMap::new();
    for table in tables {
        let pragma = format!("PRAGMA table_info(\"{}\")", table.replace('"', "\"\""));
        let mut cstmt = conn.prepare(&pragma)?;
        let cols: BTreeMap<String, String> = cstmt
            .query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        schema.insert(table, cols);
    }
    Ok(schema)
}

fn introspect_indexes(conn: &Connection) -> anyhow::Result<BTreeSet<String>> {
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_master WHERE type='index' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )?;
    let idx = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<BTreeSet<_>, _>>()?;
    Ok(idx)
}

/// Computes a structured schema diff between two SQLite databases (`before` -> `after`).
pub fn diff_sqlite_schemas(
    before: &Connection,
    after: &Connection,
) -> anyhow::Result<SchemaDiffReport> {
    let sch_a = introspect_tables_and_columns(before)?;
    let sch_b = introspect_tables_and_columns(after)?;
    let idx_a = introspect_indexes(before)?;
    let idx_b = introspect_indexes(after)?;

    let mut tables_added = Vec::new();
    let mut tables_removed = Vec::new();
    let mut columns_added = Vec::new();
    let mut columns_removed = Vec::new();
    let mut columns_type_changed = Vec::new();
    let mut migration_hints = Vec::new();

    for (t, cols_b) in &sch_b {
        if !sch_a.contains_key(t) {
            tables_added.push(t.clone());
            migration_hints.push(format!("CREATE TABLE {t} (...); -- {} columns", cols_b.len()));
        }
    }
    for t in sch_a.keys() {
        if !sch_b.contains_key(t) {
            tables_removed.push(t.clone());
            migration_hints.push(format!("DROP TABLE IF EXISTS {t};"));
        }
    }

    for (t, cols_a) in &sch_a {
        if let Some(cols_b) = sch_b.get(t) {
            for (c, ty_b) in cols_b {
                match cols_a.get(c) {
                    None => {
                        columns_added.push(format!("{t}.{c}"));
                        migration_hints.push(format!("ALTER TABLE {t} ADD COLUMN {c} {ty_b};"));
                    }
                    Some(ty_a) if !ty_a.eq_ignore_ascii_case(ty_b) => {
                        columns_type_changed.push(ColumnTypeChange {
                            table: t.clone(),
                            column: c.clone(),
                            before_type: ty_a.clone(),
                            after_type: ty_b.clone(),
                        });
                        migration_hints.push(format!(
                            "-- Rebuild table `{t}` to migrate `{c}` from {ty_a} to {ty_b}"
                        ));
                    }
                    Some(_) => {}
                }
            }
            for c in cols_a.keys() {
                if !cols_b.contains_key(c) {
                    columns_removed.push(format!("{t}.{c}"));
                    migration_hints.push(format!("ALTER TABLE {t} DROP COLUMN {c};"));
                }
            }
        }
    }

    let indexes_added: Vec<String> = idx_b.difference(&idx_a).cloned().collect();
    let indexes_removed: Vec<String> = idx_a.difference(&idx_b).cloned().collect();

    Ok(SchemaDiffReport {
        tables_added,
        tables_removed,
        columns_added,
        columns_removed,
        columns_type_changed,
        indexes_added,
        indexes_removed,
        migration_hints,
    })
}

pub fn advise_file_query(db_path: impl AsRef<Path>, sql: &str) -> anyhow::Result<IndexAdviceReport> {
    let conn = Connection::open_with_flags(db_path.as_ref(), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("failed to open SQLite DB {}", db_path.as_ref().display()))?;
    advise_query_indexes(&conn, sql)
}

pub fn diff_file_schemas(
    db_a: impl AsRef<Path>,
    db_b: impl AsRef<Path>,
) -> anyhow::Result<SchemaDiffReport> {
    let conn_a = Connection::open_with_flags(db_a.as_ref(), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("failed to open SQLite DB {}", db_a.as_ref().display()))?;
    let conn_b = Connection::open_with_flags(db_b.as_ref(), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("failed to open SQLite DB {}", db_b.as_ref().display()))?;
    diff_sqlite_schemas(&conn_a, &conn_b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advises_index_for_full_table_scan_and_diffs_sqlite_schemas() {
        let conn_a = Connection::open_in_memory().unwrap();
        conn_a
            .execute_batch(
                "CREATE TABLE meter_readings (id INTEGER PRIMARY KEY, meter_id TEXT, volts REAL);
                 INSERT INTO meter_readings VALUES (1, 'M01', 220.4), (2, 'M02', 221.0);",
            )
            .unwrap();

        let before_idx = advise_query_indexes(
            &conn_a,
            "SELECT * FROM meter_readings WHERE meter_id = 'M01' ORDER BY volts DESC",
        )
        .unwrap();
        assert_eq!(before_idx.full_table_scans, vec!["meter_readings"]);
        assert!(before_idx.uses_temp_btree);
        assert!(before_idx.recommendations.iter().any(|r| r.contains("CREATE INDEX")));

        // Apply recommended index -> full table scan disappears
        conn_a
            .execute_batch("CREATE INDEX idx_meter_readings_meter_id ON meter_readings(meter_id);")
            .unwrap();
        let after_idx = advise_query_indexes(
            &conn_a,
            "SELECT * FROM meter_readings WHERE meter_id = 'M01'",
        )
        .unwrap();
        assert!(after_idx.full_table_scans.is_empty());

        // Compare against evolved schema in conn_b
        let conn_b = Connection::open_in_memory().unwrap();
        conn_b
            .execute_batch(
                "CREATE TABLE meter_readings (id INTEGER PRIMARY KEY, meter_id TEXT, volts INTEGER, status TEXT);
                 CREATE TABLE alarms (id INTEGER PRIMARY KEY, code TEXT);
                 CREATE INDEX idx_alarms_code ON alarms(code);",
            )
            .unwrap();

        let diff = diff_sqlite_schemas(&conn_a, &conn_b).unwrap();
        assert_eq!(diff.tables_added, vec!["alarms"]);
        assert_eq!(diff.columns_added, vec!["meter_readings.status"]);
        assert_eq!(diff.columns_type_changed.len(), 1);
        assert_eq!(diff.columns_type_changed[0].column, "volts");
        assert_eq!(diff.indexes_added, vec!["idx_alarms_code"]);
        assert_eq!(diff.indexes_removed, vec!["idx_meter_readings_meter_id"]);
        assert!(diff.migration_hints.iter().any(|h| h.contains("ALTER TABLE meter_readings ADD COLUMN status")));
    }
}
