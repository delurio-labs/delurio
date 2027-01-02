//! delurio-graph/0 read and checked as `@delurio/cli` does (SPEC.md): every module here is the Rust port of the
//! TypeScript module of the same name, and gives the same output for the same graphs.

// an error that keeps a graph from loading is rare and carries its place: it is returned as it is, not boxed
#![allow(clippy::result_large_err)]

pub mod actors;
pub mod affected;
pub mod anchors;
pub mod binding;
pub mod changes;
pub mod check;
pub mod cite;
pub mod claims;
pub mod claims_change;
pub mod compare;
pub mod config;
pub mod coverage;
pub mod diff;
pub mod diff_flow;
pub mod diff_nav;
pub mod domain;
pub mod domain_names;
pub mod edges;
pub mod error;
pub mod expr;
pub mod graph;
pub mod holds;
pub mod init;
pub mod invokes;
pub mod js;
pub mod kit;
pub mod lazy;
pub mod live;
pub mod message;
pub mod modal;
pub mod model;
pub mod nav;
pub mod needs;
pub mod nodepath;
pub mod openapi;
pub mod openapi_export;
pub mod pin;
pub mod release;
pub mod schemas;
pub mod screen_only;
pub mod sources;
pub mod starts;
pub mod story;
pub mod then;
pub mod tutorial_check;
pub mod ui_check;
pub mod ui_rules;
pub mod units;
pub mod walks;
pub mod wireframe;
pub mod yaml;
