use super::*;
use crate::builtins::clixml::parse_xml;

fn found(xml: &str, path: &str) -> Vec<String> {
    let document = Element { name: "#document".into(), children: vec![parse_xml(xml).unwrap()], ..Default::default() };
    select(&document, path).unwrap().iter().map(Hit::text).collect()
}

const XML: &str = "<a><b n=\"1\">one</b><b n=\"2\">two<c>x</c> after</b><d k=\"v\"/></a>";

#[test]
fn paths_find_elements_attributes_and_text() {
    assert_eq!(found(XML, "//b"), ["one", "twox after"]);
    assert_eq!(found(XML, "/a/b/c"), ["x"]);
    assert_eq!(found(XML, "/a/*"), ["one", "twox after", ""]);
    assert_eq!(found(XML, "//@n"), ["1", "2"]);
    assert_eq!(found(XML, "//d/@*"), ["v"]);
    assert_eq!(found(XML, "//b/text()"), ["one", "two", " after"]);
    assert_eq!(found(XML, "/a/b/."), ["one", "twox after"]);
    assert_eq!(found(XML, "/a/node()").len(), 3);
    assert_eq!(found(XML, "//none"), Vec::<String>::new());
    assert_eq!(found(XML, "/"), Vec::<String>::new());
}

#[test]
fn predicates_choose_by_position_and_test() {
    assert_eq!(found(XML, "//b[2]"), ["twox after"]);
    assert_eq!(found(XML, "//b[last()]"), ["twox after"]);
    assert_eq!(found(XML, "//b[position() = 1]"), ["one"]);
    assert_eq!(found(XML, "//b[@n='2']"), ["twox after"]);
    assert_eq!(found(XML, "//b[@n != \"2\"]"), ["one"]);
    assert_eq!(found(XML, "//b[@n > 1]"), ["twox after"]);
    assert_eq!(found(XML, "//b[@n >= 1 and @n <= 1]"), ["one"]);
    assert_eq!(found(XML, "//b[@n < 2 or c]"), ["one", "twox after"]);
    assert_eq!(found(XML, "//b[c = 'x']"), ["twox after"]);
    assert_eq!(found(XML, "//b[contains(., 'wo')]"), ["twox after"]);
    assert_eq!(found(XML, "//b[starts-with(@n, '1')]"), ["one"]);
    assert_eq!(found(XML, "//b[not(c)]"), ["one"]);
    assert_eq!(found(XML, "//b[normalize-space(string()) = 'one']"), ["one"]);
    assert_eq!(found(XML, "//b[count(c) = 1]"), ["twox after"]);
    assert_eq!(found(XML, "//b[(true())][false()]"), Vec::<String>::new());
    assert_eq!(found(XML, "//@n[1]"), ["1", "2"]);
    assert_eq!(found(XML, "//none[1]"), Vec::<String>::new());
}

#[test]
fn what_it_doesnt_read_is_said() {
    let document = Element { name: "#document".into(), children: vec![parse_xml(XML).unwrap()], ..Default::default() };
    assert_eq!(select(&document, "count(//b)").unwrap_err(), "Expression must evaluate to a node-set.");
    assert!(select(&document, "//b/..").unwrap_err().contains("'..' (a parent)"));
    assert!(select(&document, "//b[lang('en')]").unwrap_err().contains("the function lang()"));
    assert!(select(&document, "//b[@n='1").unwrap_err().contains("a quote isn't closed"));
    assert!(select(&document, "//b[1").is_err());
    assert!(select(&document, "//#").is_err());
}

#[test]
fn elements_are_written_back_as_xml() {
    let root = parse_xml("<a x=\"&quot;\">t<b/>&lt;u</a>").unwrap();
    assert_eq!(outer_xml(&root), "<a x=\"&quot;\">t<b />&lt;u</a>");
    assert_eq!(inner_xml(&root), "t<b />&lt;u");
    assert_eq!(inner_text(&root), "t<u");
}

/// A path nesting brackets or parentheses thousands deep was read a level deeper for each, until the stack ran out
/// and the program stopped; it's refused past a depth no path needs.
#[test]
fn a_path_nested_too_deep_is_refused() {
    let document = Element { name: "#document".into(), children: vec![parse_xml(XML).unwrap()], ..Default::default() };
    let parens = format!("//b[{}1{}]", "(".repeat(100_000), ")".repeat(100_000));
    assert!(select(&document, &parens).unwrap_err().contains("expressions nested deeper than 64"));
    let nested = Element { name: "#document".into(), children: vec![parse_xml(&format!("{}{}", "<b>".repeat(200), "</b>".repeat(200))).unwrap()], ..Default::default() };
    let brackets = format!("/b{}{}", "[b".repeat(100_000), "]".repeat(100_000));
    assert!(select(&nested, &brackets).unwrap_err().contains("expressions nested deeper than 64"));
    assert_eq!(found(XML, "//b[((((1))))]"), ["one"]);
}
