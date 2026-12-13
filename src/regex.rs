//! Proxy Terminal's regular expressions, read as .NET reads them (PowerShell's -match, -replace, -split, [regex] and
//! Select-String are .NET's): Fabric's own engine (`fabric_regex`, made from the one Proxy Terminal began with), in its
//! .NET dialect, with .NET's escaping and error messages. A step budget stops a pattern that would backtrack without
//! end.
//!
//! Positions given out (`Match::start`, `Match::end`) are byte offsets into the text, as `str` slicing takes them.

pub use fabric_regex::*;
