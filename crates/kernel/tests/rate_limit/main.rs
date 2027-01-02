//! The rate limits with the store in memory and with the one in MySQL.

#[allow(dead_code)] // Each test program uses only a part of these.
#[path = "../common/mod.rs"]
mod common;
#[allow(dead_code)]
#[path = "../http_tools/mod.rs"]
mod http_tools;
#[path = "../limit_tools/mod.rs"]
mod limit_tools;
mod rate_limit;
mod rate_limit_integration;
