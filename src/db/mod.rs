//! SQLite: схема, WAL, миграции при старте. CRUD-модули по сущностям.

pub mod gateway;
pub mod hits;
pub mod keys;
pub mod sources;
pub mod usage;

/// Схема из раздела 4 SPEC; применяется целиком (идемпотентно) при старте.
pub const SCHEMA_SQL: &str = include_str!("schema.sql");
