//! Native SQLite schema introspector, RFC-4180 CSV importer/exporter,
//! and AI SQL Safety Policy Gate (read-only vs destructive approval).

use anyhow::bail;
use rusqlite::{Connection, OpenFlags, types::ValueRef};
use serde::{Deserialize, Serialize};

/// Safely quotes a SQLite identifier by escaping embedded double quotes.
pub fn quote_ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SqlRiskClass {
    ReadOnly,
    MutatingRequiresConsent,
}

/// Classifies an SQL statement to enforce MCP 2026-07-28 consent before writes/DDL.
pub fn classify_sql(sql: &str) -> SqlRiskClass {
    let trimmed = sql.trim();
    if trimmed.is_empty() {
        return SqlRiskClass::MutatingRequiresConsent;
    }
    // Reject multi-statement payloads (any semicolon followed by non-whitespace)
    let without_trailing_semi = trimmed.trim_end_matches(';');
    if without_trailing_semi.contains(';') {
        return SqlRiskClass::MutatingRequiresConsent;
    }
    let upper = without_trailing_semi.to_ascii_uppercase();
    let first_word = upper.split_whitespace().next().unwrap_or("");
    let dangerous_keywords = [
        "INSERT", "UPDATE", "DELETE", "DROP", "ALTER", "CREATE", "REPLACE", "TRUNCATE", "ATTACH",
        "DETACH", "VACUUM", "REINDEX",
    ];
    let tokens_clean = !upper
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|tok| dangerous_keywords.contains(&tok));

    if first_word == "PRAGMA" {
        // Only allow pure read-only PRAGMA inspections (no `=` assignment or mutating pragmas)
        let mutating_pragma = upper.contains('=')
            || upper.contains("WAL_CHECKPOINT")
            || upper.contains("WRITABLE_SCHEMA")
            || upper.contains("OPTIMIZE")
            || upper.contains("SHRINK_MEMORY");
        return if !mutating_pragma && tokens_clean {
            SqlRiskClass::ReadOnly
        } else {
            SqlRiskClass::MutatingRequiresConsent
        };
    }

    if matches!(first_word, "SELECT" | "EXPLAIN" | "WITH") && tokens_clean {
        SqlRiskClass::ReadOnly
    } else {
        SqlRiskClass::MutatingRequiresConsent
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableSchema {
    pub name: String,
    pub columns: Vec<String>,
    pub row_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryPage {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

pub struct DataStudioEngine {
    conn: Connection,
}

impl DataStudioEngine {
    pub fn open_in_memory() -> anyhow::Result<Self> {
        let conn = Connection::open_in_memory()?;
        Ok(Self { conn })
    }

    pub fn open_file(path: impl AsRef<std::path::Path>) -> anyhow::Result<Self> {
        let conn = Connection::open(path)?;
        Ok(Self { conn })
    }

    pub fn open_file_read_only(path: impl AsRef<std::path::Path>) -> anyhow::Result<Self> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Ok(Self { conn })
    }

    /// Exposes the underlying SQLite connection for live EXPLAIN QUERY PLAN analysis.
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Executes a mutating SQL statement **only** after explicit MCP 2026-07-28 operator consent.
    pub fn execute_approved_mutating(&self, sql: &str) -> anyhow::Result<usize> {
        let changed = self.conn.execute(sql, [])?;
        Ok(changed)
    }

    pub fn introspect_schema(&self) -> anyhow::Result<Vec<TableSchema>> {
        let mut stmt = self.conn.prepare(
            "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )?;
        let names: Vec<String> = stmt
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;

        let mut tables = Vec::new();
        for name in names {
            let quoted = quote_ident(&name);
            let mut col_stmt = self.conn.prepare(&format!("PRAGMA table_info({quoted})"))?;
            let columns: Vec<String> = col_stmt
                .query_map([], |row| row.get(1))?
                .collect::<Result<_, _>>()?;
            let row_count: i64 =
                self.conn
                    .query_row(&format!("SELECT COUNT(*) FROM {quoted}"), [], |r| r.get(0))?;
            tables.push(TableSchema {
                name,
                columns,
                row_count,
            });
        }
        Ok(tables)
    }

    /// Executes a read-only SQL query safely, rejecting mutating SQL without consent.
    pub fn query_read_only(&self, sql: &str) -> anyhow::Result<QueryPage> {
        if classify_sql(sql) != SqlRiskClass::ReadOnly {
            bail!("SQL statement requires explicit MCP 2026-07-28 user approval before execution");
        }
        let mut stmt = self.conn.prepare(sql)?;
        if !stmt.readonly() {
            bail!("SQLite rejected non-read-only statement without explicit approval");
        }
        let columns: Vec<String> = stmt.column_names().into_iter().map(String::from).collect();
        let col_count = columns.len();

        const MAX_ROWS: usize = 10_000;
        let rows = stmt
            .query_map([], |row| {
                let mut vals = Vec::with_capacity(col_count);
                for i in 0..col_count {
                    let s = match row.get_ref(i)? {
                        ValueRef::Null => "NULL".to_string(),
                        ValueRef::Integer(v) => v.to_string(),
                        ValueRef::Real(v) => format!("{v}"),
                        ValueRef::Text(t) => String::from_utf8_lossy(t).to_string(),
                        ValueRef::Blob(b) => format!("<{} bytes>", b.len()),
                    };
                    vals.push(s);
                }
                Ok(vals)
            })?
            .take(MAX_ROWS)
            .collect::<Result<Vec<_>, _>>()?;

        Ok(QueryPage { columns, rows })
    }


    /// Returns SQLite's `EXPLAIN QUERY PLAN` lines for a safe read-only query.
    #[allow(dead_code)]
    pub fn explain_query_plan(&self, sql: &str) -> anyhow::Result<Vec<String>> {
        if classify_sql(sql) != SqlRiskClass::ReadOnly {
            bail!("EXPLAIN blocked on non-read-only SQL");
        }
        let mut stmt = self.conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
        let lines = stmt
            .query_map([], |r| r.get::<_, String>(3))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(lines)
    }

    /// Paginated read-only table query with LIMIT / OFFSET cursor.
    #[allow(dead_code)]
    pub fn query_table_page(&self, table: &str, limit: usize, offset: usize) -> anyhow::Result<QueryPage> {
        let quoted_tbl = quote_ident(table);
        let sql = format!("SELECT * FROM {quoted_tbl} LIMIT {limit} OFFSET {offset}");
        self.query_read_only(&sql)
    }

    /// Imports an RFC-4180 CSV string into a new SQLite table inside an atomic transaction.
    pub fn import_csv(&mut self, table_name: &str, csv_text: &str) -> anyhow::Result<usize> {
        let parsed = parse_csv_rfc4180(csv_text);
        if parsed.is_empty() {
            bail!("CSV input is empty");
        }
        let headers = &parsed[0];
        let quoted_table = quote_ident(table_name);
        let cols_ddl = headers
            .iter()
            .map(|h| format!("{} TEXT", quote_ident(h)))
            .collect::<Vec<_>>()
            .join(", ");
        let placeholders = vec!["?"; headers.len()].join(", ");

        let tx = self.conn.transaction()?;
        tx.execute(
            &format!("CREATE TABLE IF NOT EXISTS {quoted_table} ({cols_ddl})"),
            [],
        )?;
        let insert_sql = format!("INSERT INTO {quoted_table} VALUES ({placeholders})");
        let mut inserted = 0usize;
        {
            let mut stmt = tx.prepare(&insert_sql)?;
            for row in parsed.iter().skip(1) {
                if row.len() == headers.len() {
                    stmt.execute(rusqlite::params_from_iter(row.iter()))?;
                    inserted += 1;
                }
            }
        }
        tx.commit()?;
        Ok(inserted)
    }
}

/// RFC-4180 compliant CSV parser handling quoted fields and escaped `""`.
pub fn parse_csv_rfc4180(input: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = input.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else {
            match c {
                '"' => in_quotes = true,
                ',' => {
                    row.push(std::mem::take(&mut field));
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                other => field.push(other),
            }
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}


/// Exports a `QueryPage` to RFC-4180 compliant CSV (quoting fields containing `,`, `"`, or newlines).
pub fn export_csv_rfc4180(page: &QueryPage) -> String {
    fn escape_field(s: &str) -> String {
        if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    }
    let mut out = String::new();
    out.push_str(&page.columns.iter().map(|c| escape_field(c)).collect::<Vec<_>>().join(","));
    out.push('\n');
    for row in &page.rows {
        out.push_str(&row.iter().map(|v| escape_field(v)).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    out
}


#[derive(Debug, Clone, Serialize)]
pub struct TableStats {
    pub table: String,
    pub row_count: i64,
    pub column_count: usize,
    pub index_count: i64,
}

impl DataStudioEngine {
    /// Exports complete `CREATE TABLE` and `CREATE INDEX` DDL from `sqlite_master`.
    pub fn export_schema_ddl(&self) -> anyhow::Result<String> {
        let mut stmt = self.conn.prepare(
            "SELECT sql FROM sqlite_master WHERE type IN ('table', 'index') AND name NOT LIKE 'sqlite_%' AND sql IS NOT NULL ORDER BY type DESC, name ASC",
        )?;
        let ddls: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ddls.into_iter().map(|s| format!("{s};")).collect::<Vec<_>>().join("\n\n"))
    }

    /// Computes live row, column, and index counts for every user table in the database.
    pub fn query_table_stats(&self) -> anyhow::Result<Vec<TableStats>> {
        let mut out = Vec::new();
        for tbl in self.introspect_schema()? {
            let quoted = quote_ident(&tbl.name);
            let row_count: i64 = self
                .conn
                .query_row(&format!("SELECT COUNT(*) FROM {quoted}"), [], |r| r.get(0))?;
            let index_count: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND tbl_name = ?1",
                [&tbl.name],
                |r| r.get(0),
            )?;
            out.push(TableStats {
                table: tbl.name,
                row_count,
                column_count: tbl.columns.len(),
                index_count,
            });
        }
        Ok(out)
    }
}


/// Exports a `QueryPage` as newline-delimited JSON (NDJSON), one JSON object per row.
pub fn export_ndjson(page: &QueryPage) -> String {
    let mut lines = Vec::with_capacity(page.rows.len());
    for row in &page.rows {
        let mut obj = serde_json::Map::with_capacity(page.columns.len());
        for (col, val) in page.columns.iter().zip(row.iter()) {
            obj.insert(col.clone(), serde_json::Value::String(val.clone()));
        }
        if let Ok(line) = serde_json::to_string(&serde_json::Value::Object(obj)) {
            lines.push(line);
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_rfc4180_csv_introspects_schema_and_blocks_destructive_sql() {
        let mut engine = DataStudioEngine::open_in_memory().unwrap();
        let csv = "meter_id,location,voltage_v\nM-001,\"Substation, North\",220.4\nM-002,\"Lab \"\"A\"\"\",221.1\n";
        let count = engine.import_csv("meters", csv).unwrap();
        assert_eq!(count, 2);

        let schema = engine.introspect_schema().unwrap();
        assert_eq!(schema.len(), 1);
        assert_eq!(schema[0].name, "meters");
        assert_eq!(schema[0].row_count, 2);
        assert_eq!(schema[0].columns, vec!["meter_id", "location", "voltage_v"]);

        let page = engine
            .query_read_only("SELECT meter_id, location FROM meters ORDER BY meter_id")
            .unwrap();
        assert_eq!(page.rows.len(), 2);
        assert_eq!(page.rows[0][1], "Substation, North");
        assert_eq!(page.rows[1][1], "Lab \"A\"");

        // Destructive SQL must be blocked without MCP consent
        assert_eq!(
            classify_sql("DROP TABLE meters"),
            SqlRiskClass::MutatingRequiresConsent
        );
        assert!(engine.query_read_only("DELETE FROM meters").is_err());

        // EXPLAIN QUERY PLAN, cursor paging, and RFC-4180 CSV export roundtrip
        let plan = engine.explain_query_plan("SELECT * FROM meters").unwrap();
        assert!(!plan.is_empty());
        let paged = engine.query_table_page("meters", 1, 1).unwrap();
        assert_eq!(paged.rows.len(), 1);
        assert_eq!(paged.rows[0][0], "M-002");
        let exported = export_csv_rfc4180(&page);
        assert!(exported.contains(r#""Substation, North""#));
        assert!(exported.contains(r#""Lab ""A""""#));

        let ddl = engine.export_schema_ddl().unwrap();
        assert!(ddl.contains("CREATE TABLE"));
        let stats = engine.query_table_stats().unwrap();
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].row_count, 2);
        assert_eq!(stats[0].column_count, 3);
        let nd = export_ndjson(&page);
        assert_eq!(nd.lines().count(), 2);
        assert!(nd.contains("Substation, North"));

    }

    #[test]
    fn blocks_mutating_pragma_and_multi_statement_sql() {
        let engine = DataStudioEngine::open_in_memory().expect("in-memory db");
        assert_eq!(classify_sql("PRAGMA user_version = 999"), SqlRiskClass::MutatingRequiresConsent);
        assert_eq!(classify_sql("PRAGMA writable_schema=ON"), SqlRiskClass::MutatingRequiresConsent);
        assert_eq!(classify_sql("SELECT 1; DROP TABLE meters;"), SqlRiskClass::MutatingRequiresConsent);
        assert!(engine.query_read_only("PRAGMA user_version = 999").is_err());
        assert!(engine.query_read_only("SELECT 1; DROP TABLE meters").is_err());
        assert!(engine.query_read_only("PRAGMA table_list").is_ok());
    }

    #[test]
    fn quotes_identifiers_with_embedded_double_quotes_safely() {
        let mut engine = DataStudioEngine::open_in_memory().unwrap();
        let weird_table = r#"evil"table_quotes"#;
        let csv = "\"col\"\"a\",val\n1,ok\n";
        let inserted = engine.import_csv(weird_table, csv).unwrap();
        assert_eq!(inserted, 1);
        let schema = engine.introspect_schema().unwrap();
        assert_eq!(schema.len(), 1);
        assert_eq!(schema[0].name, weird_table);
        assert_eq!(schema[0].row_count, 1);
        let page = engine.query_table_page(weird_table, 10, 0).unwrap();
        assert_eq!(page.rows.len(), 1);
        assert_eq!(page.columns[0], r#"col"a"#);
    }
}
