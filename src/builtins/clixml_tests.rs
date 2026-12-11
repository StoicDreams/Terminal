use super::*;

#[test]
fn xml_is_read_into_its_elements() {
    let root = parse_xml("<?xml version=\"1.0\"?>\n<!-- a note -->\n<a x=\"1\" y='&lt;2&gt;'><b>t&amp;u</b><c/><![CDATA[<raw>]]>&#65;&#x42;</a>").unwrap();
    assert_eq!((root.name.as_str(), root.attribute("x"), root.attribute("y")), ("a", Some("1"), Some("<2>")));
    assert_eq!(root.children.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["b", "c"]);
    assert_eq!((root.children[0].text.as_str(), root.text.as_str()), ("t&u", "<raw>AB"));
    assert_eq!(root.texts, [(2, "<raw>".to_string()), (2, "AB".to_string())]);
    for bad in ["<a>", "<a></b>", "<a><b></a>", "", "<a/><b/>", "<a x=1/>", "<!-- open", "<a"] {
        assert!(parse_xml(bad).is_err(), "{bad}");
    }
    assert_eq!(xml_unescape("&amp;&unknown;&#zz;"), "&&unknown;&#zz;");
}

#[test]
fn text_is_kept_with_clixmls_escapes() {
    assert_eq!(encode_text("a\nb\tc_x0041_ <&>"), "a_x000A_b_x0009_c_x005F_x0041_ &lt;&amp;&gt;");
    assert_eq!(decode_text("a_x000A_b_x005F_x0041__xZZ_"), "a\nb_x0041__xZZ_");
}

#[test]
fn lengths_of_time_and_doubles_are_written_as_dotnet_writes_them() {
    for (secs, text) in [(3723.0, "PT1H2M3S"), (1.5, "PT1.5S"), (216_000.0, "P2DT12H"), (0.0, "PT0S"), (-60.0, "-PT1M"), (86_400.0, "P1D")] {
        assert_eq!(duration_text(secs), text);
        assert_eq!(parse_duration(text), Some(secs), "{text}");
    }
    assert_eq!(parse_duration("1H"), None);
    assert_eq!(parse_duration("PTxS"), None);
    for (f, text) in [(1e20, "1E+20"), (0.1, "0.1"), (2.5, "2.5"), (1e-7, "1E-07"), (f64::NAN, "NaN"), (f64::INFINITY, "Infinity"), (f64::NEG_INFINITY, "-Infinity"), (0.0, "0")] {
        assert_eq!(double_text(f), text);
    }
}

#[test]
fn values_are_written_and_read_back() {
    let mut object = Map::new();
    object.insert("Name", Value::Str("n".into()));
    object.insert("Nothing", Value::Null);
    object.insert("Inner", Value::Map({
        let mut inner = Map::new();
        inner.insert("Deep", Value::Int(5_000_000_000));
        inner
    }));
    let mut table = Map::table();
    table.insert("k", Value::Float(f64::INFINITY));
    let values = vec![Value::Map(object), Value::Map(table), Value::List(vec![Value::Bool(false), Value::Span(1.5), Value::Version(vec![1, 2])]), Value::Str("x".into())];
    let text = write(&values);
    // (A type's names are written once, then referred to)
    assert_eq!(text.matches("<TN RefId").count(), 3);
    assert!(text.contains("<TNRef RefId=\"0\" />"));
    assert_eq!(read(&text, &|_| 0).unwrap(), values);
    let date = Value::Date(crate::clock::Date { ms: 1_767_323_045_678, offset: -360 });
    let written = write(std::slice::from_ref(&date));
    assert!(written.contains("<DT>2026-01-01T21:04:05.678-06:00</DT>"), "{written}");
    assert_eq!(read(&written, &|_| -360).unwrap(), [date]);
}

#[test]
fn clixml_powershell_wrote_is_read() {
    let text = "<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">\n  <Obj RefId=\"0\">\n    <TN RefId=\"0\">\n      <T>System.Management.Automation.PSCustomObject</T>\n      <T>System.Object</T>\n    </TN>\n    <MS>\n      <S N=\"Name\">n</S>\n      <Db N=\"Size\">2.5</Db>\n      <Obj N=\"List\" RefId=\"1\">\n        <TN RefId=\"1\">\n          <T>System.Object[]</T>\n        </TN>\n        <LST>\n          <I32>1</I32>\n          <C>99</C>\n          <G>01234567-89ab-cdef-0123-456789abcdef</G>\n        </LST>\n      </Obj>\n    </MS>\n  </Obj>\n  <Ref RefId=\"0\" />\n  <Obj RefId=\"2\"><ToString>shown</ToString></Obj>\n</Objs>";
    let values = read(text, &|_| 0).unwrap();
    assert_eq!(values.len(), 3);
    assert_eq!(values[0], values[1]);
    assert_eq!(values[0].field("List").unwrap().into_items()[1], Value::Str("c".into()));
    assert_eq!(values[2], Value::Str("shown".into()));
    assert_eq!(read("<Objs><Ref RefId=\"9\" /></Objs>", &|_| 0).unwrap_err(), "no object 9 for a <Ref>");
    assert_eq!(read("<Objs><Weird/></Objs>", &|_| 0).unwrap_err(), "it holds <Weird>, which it can't read");
    assert_eq!(read("<Objs><I32>x</I32></Objs>", &|_| 0).unwrap_err(), "<I32> holds 'x', not a number");
}

/// An attribute whose value starts with a character of more than one byte, rather than a quote, was cut inside that
/// character, which stopped the program.
#[test]
fn an_attribute_without_quotes_is_refused_whatever_it_starts_with() {
    for xml in ["<a x=\u{e9}t\u{e9}/>", "<a x=\u{1F600}>t</a>", "<a x=1/>"] {
        assert_eq!(parse_xml(xml).unwrap_err(), "an attribute's value isn't in quotes", "{xml}");
    }
    assert_eq!(parse_xml("<a x='\u{e9}'/>").unwrap().attribute("x"), Some("\u{e9}"));
}

/// XML nested deeper than the stack could follow (reading its text, a path or its values goes down a level at a time,
/// and so does letting it go) stopped the program; it's refused past a depth no document needs.
#[test]
fn xml_nested_too_deep_is_refused() {
    let deep = |n: usize| format!("{}{}", "<a>".repeat(n), "</a>".repeat(n));
    assert!(parse_xml(&deep(MAX_DEPTH)).is_ok());
    assert_eq!(parse_xml(&deep(200_000)).unwrap_err(), format!("its elements nest deeper than {MAX_DEPTH}"));
    let objects = format!("<Objs>{}<Nil/>{}</Objs>", "<Obj><LST>".repeat(100_000), "</LST></Obj>".repeat(100_000));
    assert!(read(&objects, &|_| 0).is_err());
}

/// Each <Ref> copies the object it names, so objects made of references to objects made of references (as an XML
/// entity bomb is) made ten times more values at each level: a few lines of CLIXML ran the memory out.
#[test]
fn references_copying_more_than_a_million_values_are_refused() {
    let mut text = String::from("<Objs><Obj RefId=\"0\"><LST><I32>1</I32><I32>2</I32><I32>3</I32><I32>4</I32><I32>5</I32><I32>6</I32><I32>7</I32><I32>8</I32><I32>9</I32><I32>10</I32></LST></Obj>");
    for level in 1..12 {
        text.push_str(&format!("<Obj RefId=\"{level}\"><LST>{}</LST></Obj>", format!("<Ref RefId=\"{}\" />", level - 1).repeat(10)));
    }
    text.push_str("</Objs>");
    assert_eq!(read(&text, &|_| 0).unwrap_err(), "its <Ref>s copy more than 1000000 values");
    // (A few references, as PowerShell writes for an object met again, are read)
    let few = "<Objs><Obj RefId=\"0\"><LST><I32>1</I32></LST></Obj><Ref RefId=\"0\" /><Ref RefId=\"0\" /></Objs>";
    assert_eq!(read(few, &|_| 0).unwrap().len(), 3);
}
