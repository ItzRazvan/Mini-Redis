use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::io;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::num::ParseFloatError;
use std::str::Utf8Error;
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
    UnknownCommand,
    WrongArity,
    InvalidFloat(ParseFloatError),
    ConnectionError(io::Error),
    InvalidByteSequence(Utf8Error),
}

impl Error for DbError {}

impl From<ParseFloatError> for DbError {
    fn from(err: ParseFloatError) -> Self {
        DbError::InvalidFloat(err)
    }
}

impl From<io::Error> for DbError {
    fn from(err: io::Error) -> Self {
        DbError::ConnectionError(err)
    }
}

impl From<Utf8Error> for DbError {
    fn from(err: Utf8Error) -> Self {
        DbError::InvalidByteSequence(err)
    }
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
            DbError::UnknownCommand => write!(f, "ERR Unknown command"),
            DbError::WrongArity => write!(f, "ERR Wrong number of arguments"),
            DbError::InvalidFloat(e) => write!(f, "ERR Invalid float: {e}"),
            DbError::ConnectionError(e) => write!(f, "ERR Connection error: {e}"),
            DbError::InvalidByteSequence(e) => write!(f, "ERR Invalide byte sequence: {e}"),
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

struct Redis {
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
        Ok(self.get(key)?.ttl())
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
                    let respone: String = self.get(key)?.value.to_string();
                    if respone.is_empty() {
                        return Ok("(empty)".to_string());
                    }
                    Ok(respone.to_string())
                }
                _ => Err(DbError::WrongArity),
            },
            "GET_ALL" => match parts[1..] {
                [] => Ok(self.get_all().to_redis_string()),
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
            "LPUSH" => match parts[1..] {
                [key, val] => Ok(self.lpush(key, val)?.to_string()),
                _ => Err(DbError::WrongArity),
            },
            _ => Err(DbError::UnknownCommand),
        }
    }

    pub fn execute_and_format(&mut self, input: &str) -> Result<String, DbError> {
        self.execute(input).map(|res| format!("{res}\n> "))
    }
}

// fn run(redis: &mut Redis, command: &str) {
//     match redis.execute(command) {
//         Ok(result) => println!("> {}\n{}", command, result),
//         Err(err) => println!("> {}\n {}", command, err),
//     }
// }

fn handle_client_stream(redis: &mut Redis, mut stream: TcpStream) -> Result<String, DbError> {
    let mut buffer = [0; 1024];
    stream.write_all(b"Connected to Redis\n> ")?;
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => return Ok("Client disconnected".to_string()),
            Ok(n) => {
                println!("Read {} bytes", n);
                stream.write_all(
                    redis
                        .execute_and_format(str::from_utf8(&buffer[..n])?)?
                        .as_bytes(),
                )?;
            }
            Err(e) => return Err(DbError::ConnectionError(e)),
        }
    }
}

fn tcp_server(redis: &mut Redis) -> Result<String, DbError> {
    let listener = TcpListener::bind("127.0.0.1:6767")?;

    for stream in listener.incoming() {
        println!("{}", handle_client_stream(redis, stream?)?);
    }

    Ok("Server stopped".to_string())
}

fn main() {
    let mut redis = Redis::new();

    match tcp_server(&mut redis) {
        Ok(s) => println!("{s}"),
        Err(e) => println!("{e}"),
    }

    // run(&mut redis, "SET name Razvan");
    // run(&mut redis, "SET varsta 18");
    // run(&mut redis, "GET name");
    // run(&mut redis, "DEL name");
    // run(&mut redis, "SET cine Razvan 2");

    // thread::sleep(Duration::from_millis(520));
    // run(&mut redis, "TTL cine");

    // run(&mut redis, "GET_ALL");
    // run(&mut redis, "SET map [\"Salut\" ,\"Sunt\" ,\"Razvan\"]");
    // run(&mut redis, "GET_ALL");
    // run(&mut redis, "INCR varsta");
    // run(&mut redis, "LPUSH map Salut2");
    // run(&mut redis, "LPUSH varsta Salut");
    // run(&mut redis, "GET_ALL");
    // run(&mut redis, "SET varsta2 10 -1");
    // run(&mut redis, "GET_ALL");
}
