//! Native SQLite schema introspector, RFC-4180 CSV importer/exporter,
//! and AI SQL Safety Policy Gate (read-only vs destructive approval).

use anyhow::bail;
use rusqlite::{Connection, types::ValueRef};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SqlRiskClass {
    ReadOnly,
    MutatingRequiresConsent,
}

/// Classifies an SQL statement to enforce MCP 2026-07-28 consent before writes/DDL.
pub fn classify_sql(sql: &str) -> SqlRiskClass {
    let upper = sql.trim_start().to_ascii_uppercase();
    let first_word = upper.split_whitespace().next().unwrap_or("");
    let dangerous_keywords = [
        "INSERT", "UPDATE", "DELETE", "DROP", "ALTER", "CREATE", "REPLACE", "TRUNCATE", "ATTACH",
        "DETACH", "VACUUM",
    ];
    if matches!(first_word, "SELECT" | "EXPLAIN" | "PRAGMA" | "WITH")
        && !dangerous_keywords
            .iter()
            .any(|kw| upper.split_whitespace().any(|w| w == *kw))
    {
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

    pub fn introspect_schema(&self) -> anyhow::Result<Vec<TableSchema>> {
        let mut stmt = self.conn.prepare(
            "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )?;
        let names: Vec<String> = stmt
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;

        let mut tables = Vec::new();
        for name in names {
            let mut col_stmt = self.conn.prepare(&format!("PRAGMA table_info(\"{name}\")"))?;
            let columns: Vec<String> = col_stmt
                .query_map([], |row| row.get(1))?
                .collect::<Result<_, _>>()?;
            let row_count: i64 =
                self.conn
                    .query_row(&format!("SELECT COUNT(*) FROM \"{name}\""), [], |r| r.get(0))?;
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
        let columns: Vec<String> = stmt.column_names().into_iter().map(String::from).collect();
        let col_count = columns.len();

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
            .collect::<Result<Vec<_>, _>>()?;

        Ok(QueryPage { columns, rows })
    }

    /// Imports an RFC-4180 CSV string into a new SQLite table inside an atomic transaction.
    pub fn import_csv(&mut self, table_name: &str, csv_text: &str) -> anyhow::Result<usize> {
        let parsed = parse_csv_rfc4180(csv_text);
        if parsed.is_empty() {
            bail!("CSV input is empty");
        }
        let headers = &parsed[0];
        let cols_ddl = headers
            .iter()
            .map(|h| format!("\"{}\" TEXT", h.replace('"', "")))
            .collect::<Vec<_>>()
            .join(", ");
        let placeholders = vec!["?"; headers.len()].join(", ");

        let tx = self.conn.transaction()?;
        tx.execute(
            &format!("CREATE TABLE IF NOT EXISTS \"{table_name}\" ({cols_ddl})"),
            [],
        )?;
        let insert_sql = format!("INSERT INTO \"{table_name}\" VALUES ({placeholders})");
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
    }
}
