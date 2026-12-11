//! The tests of .NET's methods as a translated script calls them.

use super::*;
use crate::builtins::testkit::{fails, ok};

#[test]
fn a_date_dotnet_cant_read_is_said_by_its_unknown_word() {
    assert_eq!(date_failure("nope"), "The string 'nope' was not recognized as a valid DateTime. There is an unknown word starting at index '0'.");
    assert_eq!(date_failure("1 Jan zz"), "The string '1 Jan zz' was not recognized as a valid DateTime. There is an unknown word starting at index '6'.");
    assert_eq!(date_failure("2020-13-45"), "String '2020-13-45' was not recognized as a valid DateTime.");
}

#[test]
fn an_index_past_the_end_is_an_arrays_bounds_or_a_lists_index() {
    assert_eq!(index_failure(true), "Index was outside the bounds of the array.");
    assert!(index_failure(false).starts_with("Index was out of range."));
}

#[test]
fn the_commands_give_dotnets_results_and_failures() {
    // (Proxy Terminal's own scripts call them too: the values are as .NET gives them)
    assert_eq!(ok("dotnet-string Substring abcdef 1 3; dotnet-string IndexOf abcabc b 2; dotnet-string LastIndexOf abcabc b 5; dotnet-string PadLeft ab 4 '*'"), "bcd\n4\n4\n**ab\n");
    assert!(fails("dotnet-string Substring abc 9").contains("Exception calling \"Substring\" with \"1\" argument(s): \"startIndex cannot be larger than length of string. (Parameter 'startIndex')\""));
    assert!(fails("dotnet-string Substring (5) 1").contains("Method invocation failed because [System.Int32] does not contain a method named 'Substring'."));
    assert_eq!(ok("let q = (list --of 'System.Collections.Generic.Queue`1[System.Int32]' 1 2); dotnet-list Peek-queue $q; dotnet-list Peek-stack $q; dotnet-list RemoveAt $q 0; $q | join ,"), "1\n2\n2\n");
    assert!(fails("dotnet-list RemoveAt ([]) 0").contains("Exception calling \"RemoveAt\" with \"1\" argument(s)"));
    assert!(fails("let h = {a: 1}; dotnet-list Add-hashtable $h A 2").contains("Item has already been added. Key in dictionary: 'a'  Key being added: 'A'"));
    assert_eq!(ok("dotnet-inner 'Exception calling \"X\" with \"1\" argument(s): \"why\"'; dotnet-inner other"), "why\nother\n");
    assert!(fails("dotnet-call File.ReadAllText 1 cat nope.txt").contains("Exception calling \"ReadAllText\" with \"1\" argument(s): \"Could not find file '"));
    assert_eq!(ok("dotnet-call Convert.ToBoolean 1 bool ' False '; dotnet-call Convert.ToInt32 1 int ' 12 '"), "false\n12\n");
    assert!(fails("dotnet-call Guid.Parse 1 str zz").contains("Unrecognized Guid format."));
}
