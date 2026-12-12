use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::thread;
use std::time::{Duration, Instant};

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

#[derive(Debug)]
enum DbError {
    WrongType,
    Missing,
    NegativeExpirationTime,
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DbError::Missing => write!(f, "ERR Entry does not exist"),
            DbError::WrongType => {
                write!(
                    f,
                    "ERR Operation against a key holding the wrong kind of value"
                )
            }
            DbError::NegativeExpirationTime => write!(
                f,
                "ERR Tried to set a negative expiration time for an entry"
            ),
        }
    }
}

impl Error for DbError {}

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

struct Redis {
    db: HashMap<String, Entry>,
}

impl Redis {
    fn new() -> Self {
        Redis { db: HashMap::new() }
    }
    fn delete_expired(&mut self) {
        self.db.retain(|_, entry| !entry.is_expired());
    }

    fn set<T: Into<Value>>(
        &mut self,
        key: &str,
        value: T,
        expires_in: Option<f64>,
    ) -> Result<bool, DbError> {
        self.delete_expired();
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
        self.delete_expired();
        self.db.remove(key).map(|_| true).ok_or(DbError::Missing)
    }

    fn len(&self) -> usize {
        self.db.values().filter(|entry| !entry.is_expired()).count()
    }

    fn set_expire(&mut self, key: &str, expire_in: f64) -> Result<bool, DbError> {
        self.delete_expired();
        let entry = self.db.get_mut(key).ok_or(DbError::Missing)?;
        entry.expires_at = Some(Instant::now() + Entry::deadline_from_f64(expire_in)?);
        Ok(true)
    }

    fn ttl(&self, key: &str) -> Result<Ttl, DbError> {
        self.db
            .get(key)
            .filter(|entry| !entry.is_expired())
            .map(|entry| entry.ttl())
            .ok_or(DbError::Missing)
    }

    fn incr(&mut self, key: &str) -> Result<i64, DbError> {
        self.delete_expired();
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

    fn lpush(&mut self, key: &str, new_value: &str) -> Result<usize, DbError> {
        self.delete_expired();
        self.db
            .get_mut(key)
            .map_or(Err(DbError::Missing), |entry| match &mut entry.value {
                Value::List(value) => {
                    value.insert(0, new_value.to_string());
                    Ok(value.len())
                }
                _ => Err(DbError::WrongType),
            })
    }
}

fn print_redis(redis: &Redis, key: &str) {
    match redis.get(key) {
        Ok(entry) => println!("{entry}"),
        Err(err) => println!("{err}"),
    }
}

fn print_all_redis(redis: &Redis) {
    println!("All Records:");
    for (key, entry) in redis.get_all() {
        println!("{key}: {entry}");
    }
}

fn main() {
    let mut redis: Redis = Redis::new();
    let _ = redis.set("name", "Razvan", None);
    let _ = redis.set("varsta", 18, None);

    print_redis(&redis, "name");

    let _ = redis.del("name");
    let _ = redis.set("cine", "Razvan", Some(2.0));

    thread::sleep(Duration::from_millis(500));
    print_all_redis(&redis);

    let _ = redis.set_expire("cine", 1.7);
    print_all_redis(&redis);

    match redis.ttl("cine") {
        Ok(ttl) => println!("ttl: {ttl}"),
        Err(err) => println!("ttl: {err}"),
    }

    thread::sleep(Duration::from_millis(2000));
    print_all_redis(&redis);

    let _ = redis.set("map", vec!["Salut", "Sunt", "Razvan"], None);
    print_all_redis(&redis);

    let _ = redis.incr("varsta");
    let _ = redis.lpush("map", "Salut2");

    match redis.lpush("varsta", "Salut") {
        Ok(res) => println!("{res:?}"),
        Err(err) => println!("{err}"),
    }

    print_all_redis(&redis);

    match redis.set("varsta2", 18, Some(-1.0)) {
        Ok(res) => println!("{res}"),
        Err(err) => println!("{err}"),
    }

    println!("{}", redis.len());
}
