use std::collections::HashMap;
use std::fmt;
use std::time::{Duration, Instant};
use crate::error::DbError;

enum Ttl {
    Persistent,
    Seconds(f64),
}

impl std::fmt::Display for Ttl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ttl::Persistent => write!(f, "persistent"),
            Ttl::Seconds(seconds) => write!(f, "{:.2}s", seconds),
        }
    }
}

enum Value {
    String(String),
    Integer(i64),
    List(Vec<String>),
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Value::String(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Value::String(value.to_string())
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Value::Integer(value)
    }
}

impl From<Vec<String>> for Value {
    fn from(value: Vec<String>) -> Self {
        Value::List(value)
    }
}

impl From<Vec<&str>> for Value {
    fn from(value: Vec<&str>) -> Self {
        Value::List(value.into_iter().map(|v| v.to_string()).collect())
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self {
            Value::String(value) => write!(f, "{value}"),
            Value::Integer(value) => write!(f, "{value}"),
            Value::List(value) => write!(f, "{value:?}"),
        }
    }
}

impl Value {
    fn parse(input: &str) -> Self {
        if input.starts_with('[') && input.ends_with(']') {
            let inner = &input[1..input.len() - 1];
            if inner.is_empty() {
                return Value::List([].to_vec());
            }

            let values: Vec<String> = inner
                .split(',')
                .map(|s| s.trim().trim_matches('"').to_string())
                .collect();

            return Value::List(values);
        }

        if let Ok(number) = input.parse::<i64>() {
            return Value::Integer(number);
        }

        Value::String(input.to_string())
    }
}

struct Entry {
    value: Value,
    expires_at: Option<Instant>,
}

impl Entry {
    fn is_expired(&self) -> bool {
        match self.expires_at {
            Some(deadline) => Instant::now() > deadline,
            None => false,
        }
    }

    fn ttl(&self) -> Ttl {
        match self.expires_at {
            Some(deadline) => Ttl::Seconds(
                deadline
                    .saturating_duration_since(Instant::now())
                    .as_secs_f64(),
            ),
            None => Ttl::Persistent,
        }
    }

    fn deadline_from_f64(deadline: f64) -> Result<Duration, DbError> {
        Duration::try_from_secs_f64(deadline).map_err(|_| DbError::NegativeExpirationTime)
    }
}

impl fmt::Display for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} | expires in: {}", self.value, self.ttl())
    }
}

pub struct Redis {
    db: HashMap<String, Entry>,
}

trait ToRedisString {
    fn to_redis_string(&self) -> String;
}

impl<'a> ToRedisString for Vec<(&'a str, &'a Entry)> {
    fn to_redis_string(&self) -> String {
        self.iter()
            .map(|(key, entry)| format!("{}: {}", key, entry.value))
            .collect::<Vec<String>>()
            .join("\n")
    }
}

impl Redis {
    pub fn new() -> Self {
        Redis { db: HashMap::new() }
    }
    pub(crate) fn delete_expired(&mut self) {
        self.db.retain(|_, entry| !entry.is_expired());
    }

    fn set<T: Into<Value>>(
        &mut self,
        key: &str,
        value: T,
        expires_in: Option<f64>,
    ) -> Result<bool, DbError> {
        Ok(self
            .db
            .insert(
                key.to_string(),
                Entry {
                    value: value.into(),
                    expires_at: expires_in
                        .map(Entry::deadline_from_f64)
                        .transpose()?
                        .map(|d| Instant::now() + d),
                },
            )
            .is_none())
    }

    fn get(&self, key: &str) -> Result<&Entry, DbError> {
        self.db
            .get(key)
            .filter(|entry| !entry.is_expired())
            .ok_or(DbError::Missing)
    }

    fn get_all(&self) -> Vec<(&str, &Entry)> {
        self.db
            .iter()
            .filter(|(_, entry)| !entry.is_expired())
            .map(|(key, entry)| (key.as_str(), entry))
            .collect()
    }

    fn del(&mut self, key: &str) -> Result<bool, DbError> {
        self.db.remove(key).map(|_| true).ok_or(DbError::Missing)
    }

    fn len(&self) -> usize {
        self.db.values().filter(|entry| !entry.is_expired()).count()
    }

    fn set_expire(&mut self, key: &str, expire_in: f64) -> Result<bool, DbError> {
        let entry = self.db.get_mut(key).ok_or(DbError::Missing)?;
        entry.expires_at = Some(Instant::now() + Entry::deadline_from_f64(expire_in)?);
        Ok(true)
    }

    fn ttl(&self, key: &str) -> Result<Ttl, DbError> {
        Ok(self.get(key)?.ttl())
    }

    fn incr(&mut self, key: &str) -> Result<i64, DbError> {
        self.db
            .get_mut(key)
            .map_or(Err(DbError::Missing), |entry| match &mut entry.value {
                Value::Integer(value) => {
                    *value += 1;
                    Ok(*value)
                }
                _ => Err(DbError::WrongType),
            })
    }

    fn lpush(&mut self, key: &str, new_values: Vec<String>) -> Result<usize, DbError> {
        match self.db.get_mut(key) {
            Some(entry) => match &mut entry.value {
                Value::List(value) => {
                    for new_value in new_values {
                        value.insert(0, new_value);
                    }
                    Ok(value.len())
                }
                _ => Err(DbError::WrongType),
            },
            None => Err(DbError::Missing),
        }
    }

    fn shutdown(&self) -> String {
        format!(
            "Redis shutdown summary:\n------------------------\nNumber of records:{}\n------------------------\nAll Records:\n{}\n------------------------",
            self.len(),
            self.get_all().to_redis_string()
        )
    }

    pub fn execute(&mut self, input: &str) -> Result<String, DbError> {
        let parts: Vec<&str> = input.split_whitespace().collect();
        if parts.is_empty() {
            return Err(DbError::UnknownCommand);
        }
        let cmd = parts[0].to_ascii_uppercase();
        match cmd.as_str() {
            "SET" => match parts.as_slice() {
                [_, key, middle @ .., ttl] if !middle.is_empty() && ttl.parse::<f64>().is_ok() => {
                    self.set(
                        key,
                        Value::parse(&middle.join(" ")),
                        Some(ttl.parse::<f64>()?),
                    )?;
                    Ok("Ok".to_string())
                }
                [_, key, rest @ ..] if !rest.is_empty() => {
                    self.set(key, Value::parse(&rest.join(" ")), None)?;
                    Ok("Ok".to_string())
                }
                _ => Err(DbError::WrongArity),
            },

            "GET" => match parts[1..] {
                [key] => {
                    let response: String = self.get(key)?.value.to_string();
                    Ok(response.to_string())
                }
                _ => Err(DbError::WrongArity),
            },
            "GET_ALL" => match parts[1..] {
                [] => {
                    let response = self.get_all().to_redis_string();
                    if response.is_empty() {
                        return Ok("(empty)".to_string());
                    }
                    Ok(response.to_string())
                }
                _ => Err(DbError::WrongArity),
            },
            "DEL" => match parts[1..] {
                [key] => {
                    self.del(key)?;
                    Ok("Ok".to_string())
                }
                _ => Err(DbError::WrongArity),
            },
            "LEN" => match parts[1..] {
                [] => Ok(self.len().to_string()),
                _ => Err(DbError::WrongArity),
            },
            "SET_EXPIRE" => match parts[1..] {
                [key, val] => {
                    self.set_expire(key, val.parse::<f64>()?)?;
                    Ok("Ok".to_string())
                }
                _ => Err(DbError::WrongArity),
            },
            "TTL" => match parts[1..] {
                [key] => Ok(self.ttl(key)?.to_string()),
                _ => Err(DbError::WrongArity),
            },
            "INCR" => match parts[1..] {
                [key] => Ok(self.incr(key)?.to_string()),
                _ => Err(DbError::WrongArity),
            },
            "LPUSH" => match parts.as_slice() {
                [_, key, values @ ..] if !values.is_empty() => {
                    let new_values: Vec<String> =
                        values.iter().map(|value| value.to_string()).collect();
                    Ok(self.lpush(key, new_values)?.to_string())
                }
                _ => Err(DbError::WrongArity),
            },
            "SHUTDOWN" => match parts[1..] {
                [] => Ok(self.shutdown()),
                _ => Err(DbError::WrongArity),
            },
            _ => Err(DbError::UnknownCommand),
        }
    }

    pub fn execute_and_format(&mut self, input: &str) -> Result<String, DbError> {
        self.execute(input).map(|res| format!("{res}\n> "))
    }
}

impl Drop for Redis {
    fn drop(&mut self) {
        println!("Dropping Redis");
    }
}
