//! How a script translated from PowerShell shows the values it puts out, as PowerShell's default formatting shows
//! them: objects of up to four fields as a table (one header for a run of objects with the same fields), more as a
//! list of `Name : value` lines, hashtables as a Name/Value table, versions as their numbers' table, dates in long
//! form and lengths of time as a list. Text and numbers are lines of their own.

use crate::value::{Map, MapKind, Value};

/// What's on the screen: the view the first object chose, which every object after it is shown in, as PowerShell
/// formats a script's output by its first object.
#[derive(Default)]
pub struct Formatting {
    view: Option<View>,
    /// Headers without PowerShell's colors ($PSStyle.OutputRendering = 'PlainText')
    pub plain: bool,
    /// A table or list was shown, so a line is left after the output ends, as PowerShell leaves one
    pub pending_blank: bool,
    /// Dates as .NET writes them on Windows (the shell sets it from the computer it runs on before each value)
    pub windows: bool,
    /// The screen's width in characters (the shell sets it before each value: its terminal's, else 80, as
    /// PowerShell's when its output isn't a terminal); 0 is 80
    pub width: usize,
    /// A list's values kept whole, not wrapped at the width, as Out-String keeps them
    pub unwrapped: bool,
}

enum View {
    /// `of`: the type of the objects the table is of
    Table { columns: Vec<String>, widths: Vec<usize>, right: Vec<bool>, of: &'static str },
    List,
    /// Format-Hex's rows, under the label of the bytes they show
    Hex(String),
    /// Test-Connection's pings, under the host they went to
    Ping(String),
}

/// Test-Connection's row (a map with PSView "ping").
fn ping_row(value: &Value) -> String {
    let field = |name: &str| cell(&field_named(value, name));
    format!("{:>4} {:<16} {:<25} {:>7} {:>10} {}", field("Ping"), field("Source"), field("Address"), field("Latency"), field("BufferSize"), field("Status"))
}

/// Format-Hex's row (a map with PSView "hex"): its offset in 16 hex digits, its bytes and their characters.
fn hex_row(value: &Value) -> String {
    let field = |name: &str| field_named(value, name);
    let bytes: Vec<String> = field("Bytes").into_items().iter().filter_map(Value::as_int).map(|b| format!("{:02X}", b as u8)).collect();
    format!("{:016X} {:<47} {}", field("Offset").as_int().unwrap_or(0), bytes.join(" "), field("Ascii").to_text())
}

/// A cell's text, as PowerShell shows it in a table or list.
fn cell(value: &Value) -> String {
    // (A list holding itself shows once, as PowerShell's cell does past its depth)
    let Some(_walking) = crate::value::walk_into("cell", value) else { return "...".into() };
    match value {
        Value::Null => String::new(),
        Value::List(items) => format!("{{{}}}", items.borrow().iter().map(cell).collect::<Vec<_>>().join(", ")),
        Value::Map(map) if matches!(map.borrow().get("ToString"), Some(Value::Str(_))) => value.to_text(),
        // (A hashtable as its entries, an object as its fields, as PowerShell's cells show them)
        Value::Map(map) if map.borrow().1.is_table() => format!("{{{}}}", map.borrow().0.iter().map(|(k, v)| format!("[{k}, {}]", v.member_text())).collect::<Vec<_>>().join(", ")),
        Value::Map(_) if crate::value::powershell_text() => value.to_text(),
        Value::Map(_) => "@{...}".to_string(),
        other => other.to_text(),
    }
}

/// Numbers and true/false are right-aligned in a table, as PowerShell aligns them.
fn right_aligned(value: &Value) -> bool {
    matches!(value, Value::Int(_) | Value::Float(_) | Value::Bool(_))
}

fn pad(text: &str, width: usize, right: bool) -> String {
    let len = text.chars().count();
    if len >= width {
        return text.to_string();
    }
    if right { format!("{}{text}", " ".repeat(width - len)) } else { format!("{text}{}", " ".repeat(width - len)) }
}

/// A table's row, its cells padded to the columns, the last left-aligned one not padded.
fn row(cells: &[String], widths: &[usize], right: &[bool]) -> String {
    let last = cells.len().saturating_sub(1);
    let parts: Vec<String> = cells
        .iter()
        .enumerate()
        .map(|(i, c)| if i == last && !right[i] { c.clone() } else { pad(c, widths[i], right[i]) })
        .collect();
    parts.join(" ")
}

/// The widest a type's own view may make a column.
const MOST_WIDTH: u64 = 1024;

const HEADER: &str = "\x1b[32;1m";
const RESET: &str = "\x1b[0m";

/// A header row in PowerShell's colors: each cell colored, the space before it inside its color.
fn header_row(cells: &[String], widths: &[usize], right: &[bool], plain: bool) -> String {
    if plain {
        return row(cells, widths, right);
    }
    let last = cells.len().saturating_sub(1);
    cells
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let text = if i == last && !right[i] { c.clone() } else { pad(c, widths[i], right[i]) };
            format!("{HEADER}{}{text}{RESET}", if i > 0 { " " } else { "" })
        })
        .collect()
}

/// The dashes under a header, each column's colored with the space between outside.
fn dash_row(columns: &[String], widths: &[usize], right: &[bool], plain: bool) -> String {
    let dashes: Vec<String> = columns.iter().map(|c| "-".repeat(c.chars().count())).collect();
    if plain {
        return row(&dashes, widths, right);
    }
    let last = dashes.len().saturating_sub(1);
    dashes
        .iter()
        .enumerate()
        .map(|(i, d)| format!("{HEADER}{}{RESET}", if i == last && !right[i] { d.clone() } else { pad(d, widths[i], right[i]) }))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lines of `Name : value`, the names padded to the longest (and in PowerShell's colors).
fn list(fields: &[(String, String)], plain: bool, screen: usize) -> Vec<String> {
    let width = fields.iter().map(|(n, _)| n.chars().count()).max().unwrap_or(0);
    // (A value too long for the screen goes on under itself, as PowerShell wraps it: its lines each wrapped at the
    // screen's width less one, by words, a word too long for a line cut)
    let indent = width + 3;
    let room = screen.saturating_sub(1).saturating_sub(indent).max(1);
    let mut lines = Vec::new();
    for (n, v) in fields {
        let label = if plain { format!("{} : ", pad(n, width, false)) } else { format!("{HEADER}{} : {RESET}", pad(n, width, false)) };
        let mut wrapped = v.split('\n').flat_map(|line| wrap(line, room)).collect::<Vec<_>>().into_iter();
        lines.push(format!("{label}{}", wrapped.next().unwrap_or_default()));
        lines.extend(wrapped.map(|more| format!("{}{more}", " ".repeat(indent))));
    }
    lines
}

/// A line wrapped into pieces of at most `room` characters, as PowerShell wraps a list's value: whole words (each
/// with the spaces after it) where they fit, a word longer than a line filling the line it starts on and going on.
fn wrap(line: &str, room: usize) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for c in line.chars() {
        match words.last_mut() {
            // (A word takes the spaces after it, and a new word starts after them)
            Some(word) if !(c != ' ' && word.ends_with(' ')) => word.push(c),
            _ => words.push(c.to_string()),
        }
    }
    let mut pieces = vec![String::new()];
    for word in words {
        let used = pieces.last().map_or(0, |p| p.chars().count());
        let size = word.chars().count();
        if used + size <= room {
            pieces.last_mut().expect("one").push_str(&word);
            continue;
        }
        if size <= room {
            pieces.push(word);
            continue;
        }
        // (Longer than a line: the line it's on filled, then the rest in lines of their own)
        let mut rest: Vec<char> = word.chars().collect();
        let mut free = room - used;
        while !rest.is_empty() {
            if free == 0 {
                pieces.push(String::new());
                free = room;
            }
            let take = free.min(rest.len());
            pieces.last_mut().expect("one").extend(rest.drain(..take));
            free -= take;
        }
    }
    pieces
}

/// A table's row cut to the screen's width less one, ending in `…`, as PowerShell cuts a row too long for its screen.
fn cut(line: String, screen: usize) -> String {
    let most = screen.saturating_sub(1).max(1);
    if line.chars().count() <= most {
        return line;
    }
    let mut kept: String = line.chars().take(most - 1).collect();
    kept.push('…');
    kept
}

const SPAN_FIELDS: [&str; 11] = ["Days", "Hours", "Minutes", "Seconds", "Milliseconds", "Ticks", "TotalDays", "TotalHours", "TotalMinutes", "TotalSeconds", "TotalMilliseconds"];

/// The keys a map standing for a .NET object keeps for how it shows, not as its fields: `ToString`, the text it
/// writes itself as, and `PSView`, the view PowerShell's format data gives its type (`"entry"` for a variable's
/// Name/Value table, or a list of the table's column widths).
pub const VIEW_KEYS: [&str; 3] = ["ToString", "PSView", "Secret"];

/// A value's fields as an object shows them, in order: a record's own, a version's numbers, a length of time's parts.
fn fields_of(value: &Value) -> Vec<(String, Value)> {
    match value {
        Value::Map(map) => map.borrow().0.iter().filter(|(k, _)| !VIEW_KEYS.contains(&k.as_str())).cloned().collect(),
        Value::Version(numbers) => ["Major", "Minor", "Build", "Revision"]
            .iter()
            .enumerate()
            .map(|(i, n)| (n.to_string(), Value::Int(numbers.get(i).copied().unwrap_or(-1))))
            .collect(),
        Value::Span(_) => SPAN_FIELDS.iter().map(|n| (n.to_string(), value.field(n).unwrap_or(Value::Null))).collect(),
        _ => Vec::new(),
    }
}

/// The type of an object shown in a table, so one of another type is shown otherwise: a hashtable's entry, or the
/// .NET type a value stands for.
fn type_of(value: &Value, entry: bool) -> &'static str {
    match value {
        _ if entry => "System.Collections.DictionaryEntry",
        Value::Map(map) => map.borrow().1.type_name(),
        Value::Version(_) => "System.Version",
        Value::Span(_) => "System.TimeSpan",
        Value::Date(_) => "System.DateTime",
        _ => "System.Object",
    }
}

/// A field of a value by its name, any case: what a table's column shows of it.
fn field_named(value: &Value, name: &str) -> Value {
    fields_of(value).into_iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v).or_else(|| value.field(name)).unwrap_or(Value::Null)
}

/// A date as PowerShell shows one on its own: its long date and time (.NET writes a narrow space before AM and PM on
/// Linux and macOS, from ICU, and a plain one on Windows): by the computer the shell runs on, not the one proxsh was
/// built for.
pub fn long_date(date: &crate::clock::Date, windows: bool) -> String {
    let space = if windows { " " } else { "\u{202f}" };
    format!("{} {}{space}{}", date.format("dddd, MMMM d, yyyy"), date.format("h:mm:ss"), date.format("tt"))
}

impl Formatting {
    /// Format-Table's lines: the items' fields (or those named) as columns as wide as their widest cell, numbers to the
    /// right, between blank lines, as PowerShell lays out a table it was given all of.
    fn formatted_table(&self, items: &[Value], property: Option<Vec<String>>, hide_headers: bool) -> Vec<String> {
        let Some(first) = items.first() else { return Vec::new() };
        let columns: Vec<String> = property.unwrap_or_else(|| fields_of(first).into_iter().map(|(n, _)| n).collect());
        if columns.is_empty() {
            return items.iter().map(Value::to_text).collect();
        }
        let rows: Vec<Vec<Value>> = items.iter().map(|item| columns.iter().map(|c| field_named(item, c)).collect()).collect();
        let cells: Vec<Vec<String>> = rows.iter().map(|r| r.iter().map(cell).collect()).collect();
        let right: Vec<bool> = rows[0].iter().map(right_aligned).collect();
        let widths: Vec<usize> = columns
            .iter()
            .enumerate()
            .map(|(i, c)| cells.iter().map(|r| r[i].chars().count()).chain([if hide_headers { 0 } else { c.chars().count() }]).max().unwrap_or(0))
            .collect();
        let screen = self.screen();
        let mut lines = vec![String::new()];
        if !hide_headers {
            lines.push(header_row(&columns, &widths, &right, self.plain));
            lines.push(dash_row(&columns, &widths, &right, self.plain));
        }
        lines.extend(cells.iter().map(|r| cut(row(r, &widths, &right), screen)));
        lines.push(String::new());
        lines
    }

    /// Format-List's lines: each item's fields (or those named) as `Name : value`, each item after a blank line.
    fn formatted_list(&self, items: &[Value], property: Option<Vec<String>>) -> Vec<String> {
        let mut lines = Vec::new();
        let screen = self.screen();
        for item in items {
            let fields: Vec<(String, String)> = match &property {
                Some(names) => names.iter().map(|n| (n.clone(), cell(&field_named(item, n)))).collect(),
                None => fields_of(item).iter().map(|(n, v)| (n.clone(), cell(v))).collect(),
            };
            lines.push(String::new());
            if fields.is_empty() {
                lines.push(item.to_text());
            } else {
                lines.extend(list(&fields, self.plain, if self.unwrapped { usize::MAX } else { screen }));
            }
        }
        if !items.is_empty() {
            lines.push(String::new());
        }
        lines
    }

    /// The screen's width.
    fn screen(&self) -> usize {
        if self.width == 0 { 80 } else { self.width }
    }

    /// The lines a value shows as, given what's already on the screen.
    pub fn lines(&mut self, value: &Value) -> Vec<String> {
        // (A list holding itself puts its items out once)
        let Some(_walking) = crate::value::walk_into("format", value) else { return Vec::new() };
        match value {
            Value::List(items) => items.borrow().iter().flat_map(|item| self.lines(item)).collect(),
            Value::Null => Vec::new(),
            // (A hashtable put out is its entries, each with its Name and Value)
            Value::Map(map) if map.borrow().1.is_table() => map
                .borrow()
                .0
                .iter()
                .flat_map(|(k, v)| {
                    let mut entry = Map::new();
                    entry.insert("Name", Value::Str(k.clone()));
                    entry.insert("Value", v.clone());
                    entry.insert("Key", Value::Str(k.clone()));
                    self.object(&Value::map(entry), true)
                })
                .collect(),
            // (An object shown as its text, as a SecureString is)
            Value::Map(map) if matches!(map.borrow().get("PSView"), Some(Value::Str(v)) if v == "text") => vec![value.to_text()],
            // (Format-Table's and Format-List's output: the items it was given, laid out as asked)
            Value::Map(map) if matches!(map.borrow().get("PSView"), Some(Value::Str(v)) if v == "format-table" || v == "format-list") => {
                let map = map.borrow();
                let items = map.get("Items").map(|i| i.clone().into_items()).unwrap_or_default();
                let property: Option<Vec<String>> = map.get("Property").filter(|p| !matches!(p, Value::Null)).map(|p| p.clone().into_items().iter().map(Value::to_text).collect());
                let table = matches!(map.get("PSView"), Some(Value::Str(v)) if v == "format-table");
                self.view = None;
                self.pending_blank = false;
                if table { self.formatted_table(&items, property, matches!(map.get("HideTableHeaders"), Some(Value::Bool(true)))) } else { self.formatted_list(&items, property) }
            }
            Value::Map(map) if matches!(map.borrow().get("PSView"), Some(Value::Str(v)) if v == "hex") => {
                self.pending_blank = true;
                let label = map.borrow().get("Label").map(Value::to_text).unwrap_or_default();
                let mut lines = Vec::new();
                // (Each label's rows under a header of its own, as PowerShell groups them)
                if !matches!(&self.view, Some(View::Hex(l)) if *l == label) {
                    lines.extend([
                        String::new(),
                        format!("   Label: {label}"),
                        String::new(),
                        "          Offset Bytes                                           Ascii".into(),
                        "                 00 01 02 03 04 05 06 07 08 09 0A 0B 0C 0D 0E 0F".into(),
                        "          ------ ----------------------------------------------- -----".into(),
                    ]);
                    self.view = Some(View::Hex(label));
                }
                lines.push(hex_row(value));
                lines
            }
            Value::Map(map) if matches!(map.borrow().get("PSView"), Some(Value::Str(v)) if v == "ping") => {
                self.pending_blank = true;
                let destination = map.borrow().get("Destination").map(Value::to_text).unwrap_or_default();
                let mut lines = Vec::new();
                if !matches!(&self.view, Some(View::Ping(d)) if *d == destination) {
                    lines.extend([
                        String::new(),
                        format!("   Destination: {destination}"),
                        String::new(),
                        "Ping Source           Address                   Latency BufferSize Status".into(),
                        "                                                   (ms)        (B)".into(),
                        "---- ------           -------                   ------- ---------- ------".into(),
                    ]);
                    self.view = Some(View::Ping(destination));
                }
                lines.push(ping_row(value));
                lines
            }
            Value::Map(_) | Value::Version(_) | Value::Span(_) => self.object(value, false),
            Value::Date(date) if self.view.is_none() => vec![String::new(), long_date(date, self.windows)],
            Value::Date(_) => self.object(value, false),
            other => {
                let mut lines = Vec::new();
                other.display_lines(&mut lines);
                lines
            }
        }
    }

    /// An object shown in the view the first object chose (choosing it when this is the first).
    fn object(&mut self, value: &Value, entry: bool) -> Vec<String> {
        self.pending_blank = true;
        let mut lines = Vec::new();
        // (An object of another type than a type's own table (a hashtable's entries, a version ...) is shown as a list
        // between its rows, as PowerShell shows it; a table of objects made in the script shows any object as a row)
        if let Some(View::Table { of, .. }) = &self.view
            && *of != MapKind::Object.type_name()
            && *of != type_of(value, entry)
        {
            let fields: Vec<(String, String)> = fields_of(value).iter().map(|(n, v)| (n.clone(), cell(v))).collect();
            lines.push(String::new());
            lines.extend(list(&fields, self.plain, self.screen()));
            lines.push(String::new());
            return lines;
        }
        if matches!(self.view, Some(View::Hex(_) | View::Ping(_))) {
            self.view = None;
            lines.push(String::new());
        }
        if self.view.is_none() {
            let fields = fields_of(value);
            let view = match value {
                Value::Map(map) => map.borrow().get("PSView").cloned(),
                _ => None,
            };
            if let Some(Value::List(widths)) = view {
                // (A type's own table, its columns as wide as its format data says: a negative width is a column
                // aligned right)
                // (A width of 0 is the last column's, unpadded: the fields after it aren't shown)
                let shown = widths.borrow().iter().position(|w| w.as_int() == Some(0)).map_or(fields.len(), |at| at + 1);
                let columns: Vec<String> = fields.iter().take(shown).map(|(n, _)| n.clone()).collect();
                let given: Vec<i64> = columns.iter().enumerate().map(|(i, c)| widths.borrow().get(i).and_then(Value::as_int).unwrap_or(c.chars().count() as i64)).collect();
                let right: Vec<bool> = given.iter().map(|w| *w < 0).collect();
                // (A map read from data may carry a PSView too: no column is wider than a screen could show)
                let widths: Vec<usize> = given.iter().map(|w| w.unsigned_abs().min(MOST_WIDTH) as usize).collect();
                lines.extend([String::new(), header_row(&columns, &widths, &right, self.plain), dash_row(&columns, &widths, &right, self.plain)]);
                self.view = Some(View::Table { columns, widths, right, of: type_of(value, entry) });
            } else if entry || matches!(view, Some(Value::Str(ref v)) if v == "entry") {
                // (A hashtable's view: Name and Value, the names in a column of 30)
                let columns = vec!["Name".to_string(), "Value".to_string()];
                let (widths, right) = (vec![30, 5], vec![false, false]);
                lines.extend([String::new(), header_row(&columns, &widths, &right, self.plain), dash_row(&columns, &widths, &right, self.plain)]);
                self.view = Some(View::Table { columns, widths, right, of: type_of(value, entry) });
            } else if fields.len() >= 5 || matches!(value, Value::Span(_)) {
                // (A list's first object has a line before it; each ends with one, as PowerShell's do)
                lines.push(String::new());
                self.view = Some(View::List);
            } else {
                let mut columns: Vec<String> = fields.iter().map(|(n, _)| n.clone()).collect();
                let cells: Vec<String> = fields.iter().map(|(_, v)| cell(v)).collect();
                let mut right: Vec<bool> = if matches!(value, Value::Version(_)) { vec![false; 4] } else { fields.iter().map(|(_, v)| right_aligned(v)).collect() };
                let mut widths: Vec<usize> = columns.iter().zip(&cells).map(|(c, v)| c.chars().count().max(v.chars().count())).collect();
                if matches!(value, Value::Version(_)) {
                    // (A version's view has its own wider columns)
                    widths = vec![6, 6, 6, 8];
                }
                // (A column starting past the screen's edge is left out, and a column alone is as wide as the screen,
                // as PowerShell lays out a table too wide for it: one starting on the screen is kept, its rows cut)
                let room = self.screen().saturating_sub(1);
                let mut start = 0;
                let shown = widths.iter().take_while(|w| {
                    let fits = start < room;
                    start += **w + 1;
                    fits
                }).count().max(1);
                columns.truncate(shown);
                widths.truncate(shown);
                right.truncate(shown);
                if let [only] = widths.as_mut_slice() {
                    *only = (*only).min(room);
                }
                lines.push(String::new());
                lines.push(header_row(&columns, &widths, &right, self.plain));
                lines.push(dash_row(&columns, &widths, &right, self.plain));
                self.view = Some(View::Table { columns, widths, right, of: type_of(value, entry) });
            }
        }
        let screen = self.screen();
        match self.view.as_ref().expect("chosen above") {
            View::Table { columns, widths, right, .. } => {
                let cells: Vec<String> = columns.iter().map(|c| cell(&field_named(value, c))).collect();
                lines.push(cut(row(&cells, widths, right), screen));
            }
            View::List => {
                let fields: Vec<(String, String)> = fields_of(value).iter().map(|(n, v)| (n.clone(), cell(v))).collect();
                lines.extend(list(&fields, self.plain, if self.unwrapped { usize::MAX } else { screen }));
                lines.push(String::new());
                self.pending_blank = false;
            }
            View::Hex(_) | View::Ping(_) => {}
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(fields: &[(&str, Value)]) -> Value {
        let mut map = Map::new();
        for (k, v) in fields {
            map.insert(*k, v.clone());
        }
        Value::map(map)
    }

    #[test]
    fn objects_show_as_powershell_shows_them() {
        let was = crate::value::set_powershell_text(true);
        let mut f = Formatting { plain: true, ..Default::default() };
        assert_eq!(f.lines(&object(&[("Name", Value::from("a")), ("Size", Value::Int(3))])), ["", "Name Size", "---- ----", "a       3"]);
        // (The next object with the same fields is the same table's row)
        assert_eq!(f.lines(&object(&[("Name", Value::from("bb")), ("Size", Value::Int(40))])), ["bb     40"]);
        // (Everything after is shown in the first object's table, as PowerShell shows it: a hashtable's entries by
        // their Name, others with blank cells)
        assert_eq!(f.lines(&Value::from("between")), ["between"]);
        let mut table = Map::table();
        table.insert("key", Value::Int(1));
        assert_eq!(f.lines(&Value::map(table.clone())), ["key      "]);
        assert_eq!(f.lines(&Value::Version(vec![1, 2, 3])), ["         "]);
        assert!(f.pending_blank);
        let mixed = object(&[("Name", Value::from("a")), ("Size", Value::Float(3.5)), ("Ok", Value::Bool(true)), ("Missing", Value::Null)]);
        assert_eq!(Formatting { plain: true, ..Default::default() }.lines(&mixed), ["", "Name Size   Ok Missing", "---- ----   -- -------", "a     3.5 True "]);
        let five = object(&[("A", Value::Int(1)), ("B", Value::Int(2)), ("C", Value::Int(3)), ("D", Value::Int(4)), ("Eee", Value::from("five"))]);
        assert_eq!(Formatting { plain: true, ..Default::default() }.lines(&five), ["", "A   : 1", "B   : 2", "C   : 3", "D   : 4", "Eee : five", ""]);
        assert_eq!(Formatting { plain: true, ..Default::default() }.lines(&Value::map(table)), ["", "Name                           Value", "----                           -----", "key                            1"]);
        assert_eq!(Formatting { plain: true, ..Default::default() }.lines(&Value::Version(vec![1, 2, 3])), ["", "Major  Minor  Build  Revision", "-----  -----  -----  --------", "1      2      3      -1"]);
        crate::value::set_powershell_text(was);
    }

    #[test]
    fn dates_lists_lengths_of_time_and_cells_of_lists_and_maps() {
        let was = crate::value::set_powershell_text(true);
        let date = Value::Date(crate::clock::Date::utc(1_772_719_629_250));
        // (A narrow space before PM on Linux and macOS, a plain one on Windows, whichever computer runs the tests)
        let mut on_windows = Formatting { plain: true, windows: true, ..Default::default() };
        assert_eq!(on_windows.lines(&date), ["", "Thursday, March 5, 2026 2:07:09 PM"]);
        let mut f = Formatting { plain: true, ..Default::default() };
        assert_eq!(f.lines(&Value::list(vec![Value::Null, date.clone()])), ["", "Thursday, March 5, 2026 2:07:09\u{202f}PM"]);
        let span = f.lines(&Value::Span(93_784.5));
        assert_eq!(span[..7], ["", "Days              : 1", "Hours             : 2", "Minutes           : 3", "Seconds           : 4", "Milliseconds      : 500", "Ticks             : 937845000000"]);
        assert_eq!(span[10..], ["TotalSeconds      : 93784.5", "TotalMilliseconds : 93784500", ""]);
        // (A date after a list view is shown in it, with none of its fields)
        assert_eq!(f.lines(&date), ["".to_string()]);
        let mut inner = Map::new();
        inner.insert("x", Value::Int(1));
        let cells = object(&[("Tags", Value::list(vec![Value::from("a"), Value::Int(2)])), ("Inner", Value::map(inner))]);
        assert_eq!(Formatting { plain: true, ..Default::default() }.lines(&cells), ["", "Tags   Inner", "----   -----", "{a, 2} @{x=1}"]);
        let mut table = Formatting { plain: true, ..Default::default() };
        table.lines(&object(&[("Year", Value::Int(1))]));
        assert_eq!(table.lines(&date), ["2026"]);
        crate::value::set_powershell_text(was);
    }
}

#[cfg(test)]
mod view_tests {
    use super::*;

    fn plain() -> Formatting {
        Formatting { plain: true, ..Default::default() }
    }

    fn object(fields: &[(&str, Value)]) -> Value {
        let mut map = Map::new();
        for (k, v) in fields {
            map.insert(*k, v.clone());
        }
        Value::map(map)
    }

    fn widths(list: &[i64]) -> Value {
        Value::list(list.iter().map(|w| Value::Int(*w)).collect())
    }

    #[test]
    fn a_types_own_view_shows_its_columns_as_wide_as_powershells() {
        let was = crate::value::set_powershell_text(true);
        // (Get-UICulture's: from pwsh's output)
        let culture = object(&[("LCID", Value::Int(1033)), ("Name", Value::from("en-US")), ("DisplayName", Value::from("English (United States)")), ("ToString", Value::from("en-US")), ("PSView", widths(&[16, 16]))]);
        assert_eq!(plain().lines(&culture), ["", "LCID             Name             DisplayName", "----             ----             -----------", "1033             en-US            English (United States)"]);
        // (Get-ExecutionPolicy -List's, right-aligned)
        let policy = object(&[("Scope", Value::from("Process")), ("ExecutionPolicy", Value::from("Unrestricted")), ("PSView", widths(&[-13, -15]))]);
        assert_eq!(plain().lines(&policy), ["", "        Scope ExecutionPolicy", "        ----- ---------------", "      Process    Unrestricted"]);
        // (Only as many fields as the view has columns)
        let more = object(&[("A", Value::Int(1)), ("B", Value::Int(2)), ("Hidden", Value::Int(3)), ("PSView", widths(&[2, 0]))]);
        assert_eq!(plain().lines(&more), ["", "A  B", "-  -", "1  2"]);
        // (A variable's view is a hashtable's: Name and Value)
        let variable = object(&[("Name", Value::from("a")), ("Value", Value::Int(5)), ("PSView", Value::from("entry"))]);
        assert_eq!(plain().lines(&variable), ["", "Name                           Value", "----                           -----", "a                              5"]);
        // (An object shown as its text; a cell of one, as its text)
        let secret = object(&[("Length", Value::Int(1)), ("Secret", Value::from("p")), ("ToString", Value::from("System.Security.SecureString")), ("PSView", Value::from("text"))]);
        assert_eq!(plain().lines(&secret), ["System.Security.SecureString"]);
        assert_eq!(plain().lines(&object(&[("Password", secret)])), ["", "Password", "--------", "System.Security.SecureString"]);
        crate::value::set_powershell_text(was);
    }

    #[test]
    fn a_views_widths_from_data_are_held_to_a_screens() {
        let was = crate::value::set_powershell_text(true);
        let huge = object(&[("A", Value::Int(1)), ("PSView", widths(&[i64::MIN + 1, 0]))]);
        let lines = plain().lines(&huge);
        crate::value::set_powershell_text(was);
        assert_eq!(lines[1].chars().count(), MOST_WIDTH as usize);
    }

    #[test]
    fn hex_rows_are_shown_under_their_label() {
        let was = crate::value::set_powershell_text(true);
        let row = |offset: i64, bytes: &[i64], ascii: &str, label: &str| {
            object(&[("Offset", Value::Int(offset)), ("Bytes", Value::list(bytes.iter().map(|b| Value::Int(*b)).collect())), ("Ascii", Value::from(ascii)), ("Label", Value::from(label)), ("PSView", Value::from("hex"))])
        };
        let mut f = plain();
        let mut lines = f.lines(&row(0, &[104, 101, 108, 108, 111], "hello", "/x/f.bin"));
        lines.extend(f.lines(&row(16, &[33], "!", "/x/f.bin")));
        lines.extend(f.lines(&row(0, &[0x61], "a", "String (System.String) <0000002A>")));
        lines.extend(f.lines(&object(&[("N", Value::Int(1))])));
        // (From pwsh's output for a file's bytes)
        assert_eq!(
            lines,
            [
                "",
                "   Label: /x/f.bin",
                "",
                "          Offset Bytes                                           Ascii",
                "                 00 01 02 03 04 05 06 07 08 09 0A 0B 0C 0D 0E 0F",
                "          ------ ----------------------------------------------- -----",
                "0000000000000000 68 65 6C 6C 6F                                  hello",
                "0000000000000010 21                                              !",
                "",
                "   Label: String (System.String) <0000002A>",
                "",
                "          Offset Bytes                                           Ascii",
                "                 00 01 02 03 04 05 06 07 08 09 0A 0B 0C 0D 0E 0F",
                "          ------ ----------------------------------------------- -----",
                "0000000000000000 61                                              a",
                "",
                "",
                "N",
                "-",
                "1",
            ]
        );
        crate::value::set_powershell_text(was);
    }

    #[test]
    fn a_list_ends_each_object_with_a_line_before_what_follows() {
        let was = crate::value::set_powershell_text(true);
        let five = object(&[("A", Value::Int(1)), ("B", Value::Int(2)), ("C", Value::Int(3)), ("D", Value::Int(4)), ("E", Value::Int(5))]);
        let mut f = plain();
        let mut lines = f.lines(&five);
        lines.extend(f.lines(&Value::from("x")));
        lines.extend(f.lines(&five));
        assert_eq!(lines, ["", "A : 1", "B : 2", "C : 3", "D : 4", "E : 5", "", "x", "A : 1", "B : 2", "C : 3", "D : 4", "E : 5", ""]);
        assert!(!f.pending_blank);
        crate::value::set_powershell_text(was);
    }
}

#[cfg(test)]
mod color_tests {
    use super::*;

    #[test]
    fn headers_are_in_powershells_colors_unless_plain() {
        let mut map = Map::new();
        map.insert("N", Value::Int(1));
        map.insert("Ok", Value::Bool(true));
        let was = crate::value::set_powershell_text(true);
        let lines = Formatting::default().lines(&Value::map(map));
        crate::value::set_powershell_text(was);
        assert_eq!(lines, ["", "\x1b[32;1mN\x1b[0m\x1b[32;1m   Ok\x1b[0m", "\x1b[32;1m-\x1b[0m \x1b[32;1m  --\x1b[0m", "1 True"]);
    }
}
