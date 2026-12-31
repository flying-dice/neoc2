//! Values on their way between JSON and PostgreSQL.

use neoc_module::Data;
use serde_json::{Map, Number, Value};
use sqlx::{
    AssertSqlSafe, Column, Postgres, Row, Type, TypeInfo, ValueRef,
    postgres::{PgArguments, PgConnection, PgRow, PgStatement, PgTypeInfo},
};

use crate::{error::Error, values};

/// In front of the JSON in the binary form of `jsonb`.
const JSONB_VERSION: u8 = 1;
/// PostgreSQL has at most 1664 columns in a result.
const MOST_CONVERTED_AT_ONCE: usize = 1000;

/// How many bytes the rows may still have.
pub struct Budget {
    left: usize,
    most: usize,
}

impl Budget {
    /// About what a value takes, with its name in an object.
    const VALUE: usize = 64;
    /// Also a small object has room for eleven values.
    const OBJECT: usize = 640;

    pub fn new(most: usize) -> Self {
        Self { left: most, most }
    }

    fn take(&mut self, bytes: usize) -> Result<(), Error> {
        let left = self.left.checked_sub(bytes);
        self.left = left.ok_or(Error::TooManyBytes(self.most))?;
        Ok(())
    }

    /// Before it is parsed, because that can take many times the size of the text.
    fn take_json(&mut self, json: &[u8]) -> Result<(), Error> {
        let mut is_in_string = false;
        let mut is_escaped = false;
        for byte in json {
            match byte {
                _ if is_escaped => is_escaped = false,
                b'\\' => is_escaped = true,
                b'"' => is_in_string = !is_in_string,
                b'{' if !is_in_string => self.take(Self::OBJECT)?,
                b'[' | b',' if !is_in_string => self.take(Self::VALUE)?,
                _ => (),
            }
        }
        Ok(())
    }
}

pub fn arguments(statement: &PgStatement, params: &[Value]) -> Result<PgArguments, Error> {
    let types = values::types(statement, params.len())?;
    let mut arguments = PgArguments::default();
    for ((number, of_postgres), value) in (1..).zip(types).zip(params) {
        add(&mut arguments, of_postgres, value)
            .map_err(|problem| Error::Parameter { number, problem })?;
    }
    Ok(arguments)
}

fn add(arguments: &mut PgArguments, of_postgres: &PgTypeInfo, value: &Value) -> Result<(), String> {
    let name = of_postgres.name();
    let data = match value {
        Value::Null => Data::Nothing,
        _ if name == "JSON" || name == "JSONB" => {
            let json = match value {
                // The script has made JSON of it already.
                Value::String(json) => json.clone(),
                Value::Number(number) => number_as_json(number),
                _ => value.to_string(),
            };
            let mut bytes = json.into_bytes();
            if name == "JSONB" {
                bytes.insert(0, JSONB_VERSION);
            }
            return values::encode(arguments, of_postgres, Some(bytes));
        }
        Value::Bool(value) => Data::Boolean(*value),
        Value::Number(number) => match number.as_i64() {
            // `f64` does not have all of these.
            Some(whole) if name == "INT8" => {
                return values::encode(arguments, of_postgres, Some(whole));
            }
            // Also 2^53 itself, because 2^53 + 1 is rounded to it.
            None if name == "INT8" && is_beyond_exact(number) => {
                return Err(format!(
                    "it is {name} in the SQL, which takes a whole number that a script has exactly"
                ));
            }
            _ => Data::Number(number.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(text) => {
            let data = Data::Text(text.clone());
            if name != "BYTEA" && !values::is_text(name) {
                // For `$1::inet`, PostgreSQL converts it once it knows that the parameter is a text.
                let text = <str as Type<Postgres>>::type_info();
                return values::add(arguments, &text, &data);
            }
            data
        }
        Value::Array(_) | Value::Object(_) => Data::Text(value.to_string()),
    };
    values::add(arguments, of_postgres, &data)
}

/// Whether the float can be another integer that was rounded.
fn is_beyond_exact(number: &Number) -> bool {
    let largest = values::LARGEST_EXACT as f64;
    number.as_f64().is_some_and(|float| float.abs() >= largest)
}

/// `@neocloud/sql` gives a large whole number of a script as a float, so that `INT8` refuses it. In JSON, it is an integer all the same, if `i64` or `u64` has it.
fn number_as_json(number: &Number) -> String {
    let integers = -(2_f64.powi(63))..2_f64.powi(64);
    match number.as_f64() {
        Some(float) if number.is_f64() && is_beyond_exact(number) && integers.contains(&float) => {
            format!("{float:.0}")
        }
        _ => number.to_string(),
    }
}

/// A value whose binary form only PostgreSQL knows, such as a `timestamptz`.
pub struct Foreign {
    row: usize,
    column: String,
    of_postgres: PgTypeInfo,
    bytes: Vec<u8>,
}

/// `number` is the index of the row. Values that [`convert`] has to put there go into `foreign`.
/// Of several columns with the same name, the last one counts.
pub fn object(
    row: &PgRow,
    number: usize,
    foreign: &mut Vec<Foreign>,
    budget: &mut Budget,
) -> Result<Map<String, Value>, Error> {
    budget.take(Budget::OBJECT)?;
    let mut object = Map::new();
    let first = foreign.len();
    for (index, column) in row.columns().iter().enumerate() {
        let column = column.name();
        let raw = row.try_get_raw(index)?;
        budget.take(Budget::VALUE + column.len())?;
        if object.contains_key(column) {
            // Otherwise `convert` would put the earlier value over this one.
            let earlier = foreign[first..]
                .iter()
                .position(|value| value.column == column);
            if let Some(earlier) = earlier {
                foreign.swap_remove(first + earlier);
            }
        }
        let value = if raw.is_null() {
            Value::Null
        } else {
            let of_postgres = raw.type_info().into_owned();
            let bytes = raw.as_bytes().map_err(sqlx::Error::Decode)?;
            budget.take(bytes.len())?;
            match of_postgres.name() {
                "BOOL" => values::decode::<bool>(row, index)?.into(),
                "INT2" => values::decode::<i16>(row, index)?.into(),
                "INT4" => values::decode::<i32>(row, index)?.into(),
                "INT8" => values::decode::<i64>(row, index)?.into(),
                "JSON" => parse(column, bytes, budget)?,
                "JSONB" => parse_jsonb(column, bytes, budget)?,
                // Of a function that returns nothing, such as `pg_advisory_xact_lock`.
                "VOID" => Value::Null,
                name if values::is_text(name) => values::decode::<String>(row, index)?.into(),
                _ => {
                    foreign.push(Foreign {
                        row: number,
                        column: column.to_owned(),
                        bytes: bytes.to_vec(),
                        of_postgres,
                    });
                    Value::Null
                }
            }
        };
        object.insert(column.to_owned(), value);
    }
    Ok(object)
}

fn parse_jsonb(column: &str, bytes: &[u8], budget: &mut Budget) -> Result<Value, Error> {
    let json = bytes.strip_prefix(&[JSONB_VERSION]).unwrap_or(bytes);
    parse(column, json, budget)
}

fn parse(column: &str, json: &[u8], budget: &mut Budget) -> Result<Value, Error> {
    budget.take_json(json)?;
    serde_json::from_slice(json).map_err(|error| Error::Column {
        name: column.to_owned(),
        problem: error.to_string(),
    })
}

/// Lets PostgreSQL make JSON of the values, and puts it into the rows.
pub async fn convert(
    connection: &mut PgConnection,
    foreign: &[Foreign],
    rows: &mut [Map<String, Value>],
    budget: &mut Budget,
) -> Result<(), Error> {
    for chunk in foreign.chunks(MOST_CONVERTED_AT_ONCE) {
        let mut arguments = PgArguments::default();
        for value in chunk {
            values::encode(
                &mut arguments,
                &value.of_postgres,
                Some(value.bytes.clone()),
            )
            .map_err(|problem| Error::Column {
                name: value.column.clone(),
                problem,
            })?;
        }
        let calls: Vec<_> = (1..=chunk.len())
            .map(|number| format!("to_jsonb(${number})"))
            .collect();
        let sql = format!("SELECT {}", calls.join(", "));
        let query = sqlx::query_with(AssertSqlSafe(sql), arguments);
        let converted = query.fetch_one(&mut *connection).await?;
        for (index, value) in chunk.iter().enumerate() {
            let raw = converted.try_get_raw(index)?;
            let bytes = raw.as_bytes().map_err(sqlx::Error::Decode)?;
            budget.take(bytes.len())?;
            let json = parse_jsonb(&value.column, bytes, budget)?;
            rows[value.row].insert(value.column.clone(), json);
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use app_databases::AppDatabases;
    use serde_json::json;
    use tokio::runtime::Runtime;

    use crate::{Pool, server::Server};

    #[test]
    fn the_last_of_several_columns_with_the_same_name_counts() {
        let server = Server::start();
        let databases = AppDatabases::new(server.administrator());
        let options = Runtime::new().unwrap().block_on(databases.open("columns"));
        let pool = Pool::new(options.unwrap(), 1 << 20).unwrap();
        // PostgreSQL converts a `numeric`, but not an `int`.
        for (columns, expected) in [
            ("1.5::numeric AS v, 2::int AS v", json!({ "v": 2 })),
            ("2::int AS v, 1.5::numeric AS v", json!({ "v": 1.5 })),
            ("1.5::numeric AS v, 2.5::numeric AS v", json!({ "v": 2.5 })),
            (
                "1.5::numeric AS v, NULL::numeric AS v",
                json!({ "v": null }),
            ),
            (
                "1.5::numeric AS v, 2.5::numeric AS v, 3::int AS v",
                json!({ "v": 3 }),
            ),
            (
                "0.5::numeric AS a, 1.5::numeric AS v, 2.5::numeric AS b, 2::int AS v",
                json!({ "a": 0.5, "v": 2, "b": 2.5 }),
            ),
        ] {
            let rows = pool.query(&format!("SELECT {columns}"), &[]).unwrap();
            assert_eq!(rows, json!([expected]), "{columns}");
        }
        // Only values of the same row are replaced.
        let sql = "SELECT n + 0.5 AS a, n + 0.5 AS v, n AS v FROM generate_series(1, 2) n";
        let expected = json!([{ "a": 1.5, "v": 1 }, { "a": 2.5, "v": 2 }]);
        assert_eq!(pool.query(sql, &[]).unwrap(), expected);
    }
}
