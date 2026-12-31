//! Values on their way between scripts and PostgreSQL. A type that is not here goes as a text, with a cast in the SQL.

use neoc_module::Data;
use sqlx::{
    Arguments, Column, Decode, Either, Encode, Postgres, Row, Statement, Type, TypeInfo, ValueRef,
    encode::IsNull,
    error::BoxDynError,
    postgres::{PgArgumentBuffer, PgArguments, PgRow, PgStatement, PgTypeInfo},
};

use crate::error::Error;

/// Every whole number up to this one is a number in scripts too.
pub const LARGEST_EXACT: i64 = 1 << 53;

pub fn arguments(statement: &PgStatement, parameters: &[Data]) -> Result<PgArguments, Error> {
    let types = types(statement, parameters.len())?;
    let mut arguments = PgArguments::default();
    for ((number, of_postgres), parameter) in (1..).zip(types).zip(parameters) {
        add(&mut arguments, of_postgres, parameter.get("value"))
            .map_err(|problem| Error::Parameter { number, problem })?;
    }
    Ok(arguments)
}

/// Those of the parameters. Fails if not as many are `given`.
pub fn types(statement: &PgStatement, given: usize) -> Result<&[PgTypeInfo], Error> {
    let types = match statement.parameters() {
        Some(Either::Left(types)) => types,
        _ => &[],
    };
    if types.len() != given {
        return Err(Error::Parameters {
            expected: types.len(),
            given,
        });
    }
    Ok(types)
}

pub fn add(
    arguments: &mut PgArguments,
    of_postgres: &PgTypeInfo,
    value: &Data,
) -> Result<(), String> {
    let name = of_postgres.name();
    let wrong = |expected: &str| Err(format!("it is {name} in the SQL, which takes {expected}"));
    match (name, value) {
        // All types have the same `NULL`.
        (_, Data::Nothing) => encode(arguments, of_postgres, None::<&str>),
        ("BOOL", Data::Boolean(value)) => encode(arguments, of_postgres, Some(*value)),
        ("BOOL", _) => wrong("a boolean"),
        ("INT2" | "INT4" | "INT8", Data::Number(number)) => {
            let Some(whole) = whole(*number) else {
                return wrong("a whole number that a script has exactly");
            };
            let fits =
                match name {
                    "INT2" => i16::try_from(whole)
                        .map(|value| encode(arguments, of_postgres, Some(value))),
                    "INT4" => i32::try_from(whole)
                        .map(|value| encode(arguments, of_postgres, Some(value))),
                    _ => Ok(encode(arguments, of_postgres, Some(whole))),
                };
            fits.unwrap_or_else(|_| wrong("a smaller number"))
        }
        // As in PostgreSQL, `0.1` becomes the nearest number that there is.
        ("FLOAT4", Data::Number(number)) => {
            let nearest = *number as f32;
            let is_other = number.fract() == 0.0 && f64::from(nearest) != *number;
            if is_other {
                return wrong("a number with fewer digits");
            }
            encode(arguments, of_postgres, Some(nearest))
        }
        ("FLOAT8", Data::Number(number)) => encode(arguments, of_postgres, Some(*number)),
        ("INT2" | "INT4" | "INT8" | "FLOAT4" | "FLOAT8", _) => wrong("a number"),
        ("BYTEA", Data::Text(text)) => encode(arguments, of_postgres, Some(text.as_bytes())),
        ("BYTEA", Data::Bytes(bytes)) => encode(arguments, of_postgres, Some(bytes.as_slice())),
        ("BYTEA", _) => wrong("a string or a buffer"),
        (_, Data::Text(text)) if is_text(name) => {
            encode(arguments, of_postgres, Some(text.as_str()))
        }
        _ if is_text(name) => wrong("a string in UTF-8"),
        _ => Err(format!(
            "it is {name} in the SQL. Bind a string, and write `$1::text::{name}` with the number of the parameter"
        )),
    }
}

/// `value` must have the binary form of the type `of_postgres`, whatever `T` is.
pub fn encode<'a, T: Encode<'a, Postgres> + Type<Postgres> + 'a>(
    arguments: &mut PgArguments,
    of_postgres: &PgTypeInfo,
    value: Option<T>,
) -> Result<(), String> {
    let value = Typed(value, of_postgres.clone());
    arguments.add(value).map_err(|error| error.to_string())
}

/// A value, or `NULL`, that sqlx sends with the type that PostgreSQL has said, and not with that of `T`.
struct Typed<T>(Option<T>, PgTypeInfo);

impl<T: Type<Postgres>> Type<Postgres> for Typed<T> {
    fn type_info() -> PgTypeInfo {
        T::type_info()
    }
}

impl<'a, T: Encode<'a, Postgres> + Type<Postgres> + 'a> Encode<'a, Postgres> for Typed<T> {
    fn encode_by_ref(&self, buffer: &mut PgArgumentBuffer) -> Result<IsNull, BoxDynError> {
        self.0.encode_by_ref(buffer)
    }

    fn produces(&self) -> Option<PgTypeInfo> {
        Some(self.1.clone())
    }
}

fn whole(number: f64) -> Option<i64> {
    let is_exact = number.fract() == 0.0 && number.abs() <= LARGEST_EXACT as f64;
    is_exact.then_some(number as i64)
}

pub fn value(row: &PgRow, index: usize) -> Result<Data, Error> {
    let name = || row.column(index).name().to_owned();
    let problem = |problem| Error::Column {
        name: name(),
        problem,
    };
    let value = row.try_get_raw(index)?;
    if value.is_null() {
        return Ok(Data::Nothing);
    }
    let of_postgres = value.type_info().into_owned();
    match of_postgres.name() {
        "BOOL" => decode::<bool>(row, index).map(Data::Boolean),
        "INT2" => decode::<i16>(row, index).map(|value| Data::Number(value.into())),
        "INT4" => decode::<i32>(row, index).map(|value| Data::Number(value.into())),
        "INT8" => {
            let value = decode::<i64>(row, index)?;
            if value.unsigned_abs() > LARGEST_EXACT.unsigned_abs() {
                return Err(problem(format!(
                    "{value} is too large for a number. Select it as `::text`"
                )));
            }
            Ok(Data::Number(value as f64))
        }
        "FLOAT4" => decode::<f32>(row, index).map(|value| Data::Number(value.into())),
        "FLOAT8" => decode::<f64>(row, index).map(Data::Number),
        "BYTEA" => decode::<Vec<u8>>(row, index).map(Data::Bytes),
        name if is_text(name) => decode::<String>(row, index).map(Data::Text),
        name => Err(problem(format!("it is {name}. Select it as `::text`"))),
    }
}

/// `NULL` is not for this.
pub fn decode<'a, T>(row: &'a PgRow, index: usize) -> Result<T, Error>
where
    T: Decode<'a, Postgres> + Type<Postgres>,
{
    Ok(row.try_get(index)?)
}

pub fn is_text(name: &str) -> bool {
    ["TEXT", "VARCHAR", "CHAR", "NAME", "UNKNOWN", "citext"].contains(&name)
}
