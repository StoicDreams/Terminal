//! What .NET's static methods and members, values' methods and members become, and what they refuse.

use super::tests::{refuses, translates};

#[test]
fn static_paths_and_files() {
    translates(&[
        ("[System.IO.Path]::GetTempPath()", "(tempdir)\n"),
        ("[IO.Path]::Combine('a', 'b')", "(join-path \"a\" \"b\")\n"),
        ("[IO.Path]::Join('a', 'b', 'c')", "(join-path \"a\" \"b\" \"c\")\n"),
        ("[IO.Path]::GetFileName($p)", "(basename $p)\n"),
        ("[IO.Path]::GetFileNameWithoutExtension($p)", "(basename --stem $p)\n"),
        ("[IO.Path]::GetExtension($p)", "(basename --ext $p)\n"),
        ("[IO.Path]::GetDirectoryName($p)", "(dirname $p)\n"),
        ("[System.IO.File]::ReadAllText($p)", "(dotnet-call File.ReadAllText 1 cat $p)\n"),
        ("[IO.File]::ReadAllText($p, [Text.Encoding]::UTF8)", "(dotnet-call File.ReadAllText 2 cat $p)\n"),
        ("[IO.File]::ReadAllLines($p)", "(dotnet-call File.ReadAllLines 1 cat --lines $p)\n"),
        ("[IO.File]::WriteAllText($p, 'x')", "(dotnet-call File.WriteAllText 2 save -n $p \"x\")\n"),
        ("[IO.File]::WriteAllText($p, 'x', [Text.Encoding]::UTF8)", "(dotnet-call File.WriteAllText 3 save -n $p \"x\")\n"),
        ("[IO.File]::WriteAllLines($p, $lines)", "(dotnet-call File.WriteAllLines 2 save $p $lines)\n"),
        ("[IO.File]::AppendAllText($p, 'x')", "(dotnet-call File.AppendAllText 2 save -a -n $p \"x\")\n"),
        ("[IO.File]::Exists($p)", "(exists --file $p)\n"),
        ("[IO.Directory]::Exists($p)", "(exists --dir $p)\n"),
        ("[IO.Directory]::CreateDirectory($p)", "(dotnet-call Directory.CreateDirectory 1 mkdir -p $p)\n"),
        ("[System.IO.Path]::GetTempFileName()", "(tempfile)\n"),
        ("[System.IO.Path]::GetRandomFileName()", "((guid --format N | substr 0 8) + \".\" + (guid --format N | substr 0 3))\n"),
        ("[System.IO.Path]::GetRelativePath($a, $b)", "(relative-path $a $b)\n"),
        ("[System.IO.Path]::GetFullPath($p)", "(dotnet-call Path.GetFullPath 1 full-path $p)\n"),
        ("[System.IO.Path]::GetFullPath($p, $base)", "(full-path --from $base $p)\n"),
        ("[System.IO.Path]::IsPathRooted($p)", "(full-path --is-rooted $p)\n"),
        ("[System.IO.Path]::IsPathFullyQualified($p)", "(full-path --is-qualified $p)\n"),
        ("[System.IO.Path]::ChangeExtension($p, '.md')", "(join-path (dirname $p) (basename --stem $p)) + (if null == \".md\" { \"\" } else if (\".md\" | starts-with \".\") { \".md\" } else { \".\" + \".md\" })\n"),
        ("[System.IO.Path]::HasExtension($p)", "(basename --ext $p) != \"\"\n"),
        ("[System.IO.Path]::GetPathRoot($p)", "(full-path --root $p)\n"),
        ("[System.IO.Path]::GetInvalidFileNameChars()", "[\"<\", \">\", \":\", '\"', \"/\", \"\\\\\", \"|\", \"?\", \"*\"]\n"),
        ("[System.IO.Path]::GetInvalidPathChars()", "[\"<\", \">\", \":\", '\"', \"/\", \"\\\\\", \"|\", \"?\", \"*\"]\n"),
        ("[IO.File]::ReadLines($p)", "(dotnet-call File.ReadLines 1 cat --lines $p)\n"),
        ("[IO.File]::ReadAllBytes($p)", "(dotnet-call File.ReadAllBytes 1 cat --bytes $p)\n"),
        ("[IO.File]::WriteAllBytes($p, $bytes)", "(dotnet-call File.WriteAllBytes 2 save --bytes $p $bytes)\n"),
        ("[IO.File]::AppendAllLines($p, $lines)", "(dotnet-call File.AppendAllLines 2 save -a $p $lines)\n"),
        ("[IO.File]::Delete($p)", "(dotnet-call File.Delete 1 rm -f $p)\n"),
        ("[IO.File]::Copy($a, $b)", "(dotnet-call File.Copy 2 cp -n $a $b)\n"),
        ("[IO.File]::Copy($a, $b, $true)", "(if (1 == 1) { dotnet-call File.Copy 3 cp -f $a $b } else { dotnet-call File.Copy 3 cp -n $a $b })\n"),
        ("[IO.File]::Move($a, $b)", "(dotnet-call File.Move 2 mv -n $a $b)\n"),
        ("[IO.File]::GetLastWriteTime($p)", "(stat $p).modified\n"),
        ("[IO.File]::OpenRead($p)", "{Stream: (dotnet-call File.OpenRead 1 full-path $p)}\n"),
        ("[IO.Directory]::GetFiles($p)", "(dotnet-call Directory.GetFiles 1 ls --files $p | get path)\n"),
        ("[IO.Directory]::GetFiles($p, '*.js')", "(dotnet-call Directory.GetFiles 2 ls --files $p --filter \"*.js\" | get path)\n"),
        ("[IO.Directory]::GetDirectories($p)", "(dotnet-call Directory.GetDirectories 1 ls --dirs $p | get path)\n"),
        ("[IO.Directory]::Delete($p)", "(dotnet-call Directory.Delete 1 rm $p)\n"),
        ("[IO.Directory]::Delete($p, $true)", "(dotnet-call Directory.Delete 2 rm -r $p)\n"),
        // (Not its contents when the second argument is false: they were deleted too)
        ("[IO.Directory]::Delete($p, $false)", "(dotnet-call Directory.Delete 2 rm $p)\n"),
        ("[IO.Directory]::Delete($p, $deep)", "(if (bool $deep) { dotnet-call Directory.Delete 2 rm -r $p } else { dotnet-call Directory.Delete 2 rm $p })\n"),
        ("[IO.Directory]::GetCurrentDirectory()", "(pwd)\n"),
        ("[IO.Directory]::SetCurrentDirectory($p)", "(dotnet-call Directory.SetCurrentDirectory 1 cd $p)\n"),
        ("[IO.Directory]::CreateTempSubdirectory()", "(stat (tempdir --new))\n"),
        ("[IO.Directory]::CreateTempSubdirectory('pre')", "(stat (tempdir --new \"pre\"))\n"),
    ]);
    refuses(&[
        ("[System.IO.File]::Encrypt($p)", "line 1: [System.IO.File]::Encrypt() isn't translated"),
    ]);
}

#[test]
fn static_regex() {
    translates(&[
        ("[regex]::Escape($t)", "(regex-escape $t)\n"),
        ("[System.Text.RegularExpressions.Regex]::Escape($t)", "(regex-escape $t)\n"),
        ("[regex]::IsMatch($t, 'a')", "$t =~ \"a\"\n"),
        ("[regex]::IsMatch($t, 'a', 'IgnoreCase')", "$t =~ (\"(?i)\" + \"a\")\n"),
        ("[regex]::IsMatch($t, 'a', [System.Text.RegularExpressions.RegexOptions]::IgnoreCase)", "$t =~ (\"(?i)\" + \"a\")\n"),
        ("[regex]::Replace($t, 'a', 'b')", "($t | dotnet-call Regex.Replace 3 replace -r \"a\" \"b\")\n"),
        ("[regex]::Replace($t, 'a', { 'b' })", "($t | replace -r --text \"a\" \"b\")\n"),
        ("[regex]::Match($t, 'a')", "(dotnet-call Regex.Match 2 regex-match \"a\" $t)\n"),
        ("[regex]::Match($t, 'a', 'IgnoreCase')", "(dotnet-call Regex.Match 3 regex-match -i \"a\" $t)\n"),
        ("[regex]::Matches($t, 'a')", "(dotnet-call Regex.Matches 2 regex-match -a \"a\" $t)\n"),
        ("[regex]::Split($t, ',')", "($t | dotnet-call Regex.Split 2 split -r \",\" | list)\n"),
        ("[regex]::Unescape($t)", "($t | replace -r '\\\\(.)' '$1')\n"),
        ("[regex]::new('a')", "(dotnet-call Regex..ctor 1 str \"a\")\n"),
        ("[regex]::new('a', 'IgnoreCase')", "(dotnet-call Regex..ctor 2 str (\"(?i)\" + \"a\"))\n"),
    ]);
    refuses(&[
        ("[regex]::Replace($t, 'a', { $args[0].Value.ToUpper() })", "line 1: [regex]::Replace() with a block that uses the match isn't translated"),
        ("[regex]::Escape()", "line 1: [regex]::Escape() isn't translated"),
    ]);
}

#[test]
fn static_math_and_text() {
    translates(&[
        ("[math]::Round(2.5)", "(round 2.5)\n"),
        ("[math]::Round($x, 2)", "(round $x 2)\n"),
        ("[math]::Floor($x)", "(math floor $x)\n"),
        ("[math]::Ceiling($x)", "(math ceiling $x)\n"),
        ("[math]::Abs($x)", "(math abs $x)\n"),
        ("[math]::Min($a, $b)", "(math min $a $b)\n"),
        ("[math]::Max($a, $b)", "(math max $a $b)\n"),
        ("[math]::Pow(2, 8)", "(math pow 2 8)\n"),
        ("[math]::Sqrt(9)", "(math sqrt 9)\n"),
        ("[math]::Truncate($x)", "(math truncate $x)\n"),
        ("[math]::Log($x)", "(math log $x)\n"),
        ("[math]::Log10($x)", "(math log10 $x)\n"),
        ("[math]::Exp($x)", "(math exp $x)\n"),
        ("[math]::Sign($x)", "(math sign $x)\n"),
        ("[math]::Clamp($x, 0, 10)", "(math min (math max $x 0) 10)\n"),
        ("[System.Math]::Round(1.5)", "(round 1.5)\n"),
        ("[string]::IsNullOrEmpty($s)", "(str $s) == \"\"\n"),
        ("[string]::IsNullOrWhiteSpace($s)", "(str $s | trim) == \"\"\n"),
        ("[string]::Join(',', $list)", "($list | join \",\")\n"),
        ("[string]::Format('{0}', $x)", "(dotnet-call String.Format 2 format \"{0}\" $x)\n"),
        ("[string]::Concat($a, $b)", "([$a, $b] | join \"\")\n"),
        ("[string]::new('=', 3)", "(\"=\" * 3)\n"),
        // (Ordered as .NET's culture orders text, and ignoring case when asked: both were ordered by codes, minding case)
        ("[string]::Compare($a, $b)", "(if $a == $b { 0 } else if $a < $b { -1 } else { 1 })\n"),
        ("[string]::Compare($a, $b, $true)", "(if $a eqi $b { 0 } else if $a lti $b { -1 } else { 1 })\n"),
        ("[System.Net.WebUtility]::HtmlEncode($t)", "(html-encode $t)\n"),
        ("[System.Web.HttpUtility]::HtmlEncode($t)", "(html-encode $t)\n"),
        ("[System.Net.WebUtility]::HtmlDecode($t)", "(html-encode -d $t)\n"),
        ("[System.Net.WebUtility]::UrlEncode($t)", "(url-encode $t | replace \"%20\" \"+\")\n"),
        ("[System.Net.WebUtility]::UrlDecode($t)", "(url-decode $t)\n"),
        ("[uri]::EscapeDataString($t)", "(url-encode $t)\n"),
        ("[uri]::UnescapeDataString($t)", "(url-decode ((str $t) | replace \"+\" \"%2B\"))\n"),
        ("[char]::IsDigit($c)", "(str $c) =~ '^\\d$'\n"),
        ("[char]::IsLetter($c)", "(str $c) =~ '^\\p{L}$'\n"),
        ("[char]::IsWhiteSpace($c)", "(str $c) =~ '^\\s$'\n"),
        ("[char]::IsUpper($c)", "(str $c) =~ '^\\p{Lu}$'\n"),
        ("[char]::IsLower($c)", "(str $c) =~ '^\\p{Ll}$'\n"),
        ("[char]::IsLetterOrDigit($c)", "(str $c) =~ '^[\\p{L}\\d]$'\n"),
    ]);
    // (It keeps a URI's : / ? # and the like, which url-encode escaped: refused rather than changed)
    refuses(&[("[uri]::EscapeUriString($t)", "line 1: [uri]::EscapeUriString() isn't translated")]);
}

#[test]
fn static_environment_and_console() {
    translates(&[
        ("[Environment]::GetEnvironmentVariable('HOME')", "$env[\"HOME\"]\n"),
        ("[Environment]::GetEnvironmentVariable('HOME', 'User')", "(env-var --target \"User\" \"HOME\")\n"),
        ("[Environment]::SetEnvironmentVariable('A', 'b')", "(env-var --set \"A\" \"b\")\n"),
        ("[Environment]::SetEnvironmentVariable('A', 'b', 'Machine')", "(env-var --set --target \"Machine\" \"A\" \"b\")\n"),
        ("[Environment]::GetFolderPath('ApplicationData')", "(dotnet-call Environment.GetFolderPath 1 special-folder \"ApplicationData\")\n"),
        ("[Environment]::GetCommandLineArgs()", "$args\n"),
        ("[Environment]::NewLine", "\"\\n\"\n"),
        ("[Environment]::ProcessorCount", "(cpu-count)\n"),
        ("[Environment]::MachineName", "(host-name)\n"),
        ("[Environment]::UserName", "(if $os == \"windows\" { $env.USERNAME } else { $env.USER })\n"),
        ("[Environment]::CurrentDirectory", "(pwd)\n"),
        ("[Environment]::Is64BitOperatingSystem", "(1 == 1)\n"),
        ("[Environment]::Is64BitProcess", "(1 == 1)\n"),
        ("[Environment]::OSVersion.Platform", "(if $os == \"windows\" { \"Win32NT\" } else { \"Unix\" })\n"),
        ("[Environment]::OSVersion.VersionString", "$os\n"),
        ("[Console]::WriteLine('x')", "(print \"x\")\n"),
        ("[Console]::WriteLine()", "(print )\n"),
        ("[Console]::Write('x')", "(print -n \"x\")\n"),
        ("[Console]::ReadLine()", "(read-line)\n"),
        ("[Console]::Error.WriteLine('x')", "(eprint \"x\")\n"),
        ("[Console]::Out.WriteLine('x')", "(print \"x\")\n"),
        ("[Console]::Out.Write('x')", "(print -n \"x\")\n"),
        ("[Console]::Error.Write('x')", "(eprint -n \"x\")\n"),
        ("[System.Threading.Thread]::Sleep(500)", "(dotnet-check Thread.Sleep 1 500; sleep (500 / 1000))\n"),
        ("[Threading.Thread]::Sleep($ms)", "(dotnet-check Thread.Sleep 1 $ms; sleep ($ms / 1000))\n"),
    ]);
    refuses(&[
        ("[Environment]::GetFolderPath([Environment+SpecialFolder]::LocalApplicationData)", "line 1: [environment+specialfolder]::LocalApplicationData isn't translated"),
        ("[Environment]::OSVersion.Major", "line 1: [environment]::OSVersion isn't translated"),
        ("[Environment]::TickCount", "line 1: [environment]::TickCount isn't translated"),
    ]);
}

#[test]
fn static_conversions_and_encodings() {
    translates(&[
        ("[Convert]::ToBase64String($bytes)", "(base64 $bytes)\n"),
        ("[Convert]::FromBase64String($t)", "(dotnet-call Convert.FromBase64String 1 base64 -d --bytes $t)\n"),
        ("[Convert]::ToHexString($bytes)", "($bytes | each { format \"{0:X2}\" $it } | join \"\")\n"),
        ("[Convert]::ToInt32($t)", "(dotnet-call Convert.ToInt32 1 int --of int32 $t)\n"),
        ("[Convert]::ToInt64($t)", "(dotnet-call Convert.ToInt64 1 int $t)\n"),
        ("[Convert]::ToInt16($t)", "(dotnet-call Convert.ToInt16 1 int --of int16 $t)\n"),
        ("[Convert]::ToInt32($t, 16)", "((int --of uint32 (\"0x\" + $t)) | each { if $it > 2147483647 { $it - 4294967296 } else { $it } })\n"),
        ("[Convert]::ToDouble($t)", "(dotnet-call Convert.ToDouble 1 float $t)\n"),
        ("[Convert]::ToString($x)", "(str $x)\n"),
        ("[Convert]::ToBoolean($t)", "(dotnet-call Convert.ToBoolean 1 bool $t)\n"),
        ("[BitConverter]::GetBytes([int]1)", "(bytes --int32 (int --of int32 1))\n"),
        ("[BitConverter]::GetBytes($n)", "(bytes --int64 $n)\n"),
        ("[BitConverter]::ToInt32($bytes, 0)", "(dotnet-check BitConverter.ToInt32 2 $bytes 0; (bytes -d --int32 ($bytes | skip 0 --keep-nulls | list)))\n"),
        ("[BitConverter]::ToInt64($bytes)", "(dotnet-check BitConverter.ToInt64 1 $bytes 0; (bytes -d --int64 ($bytes | skip 0 --keep-nulls | list)))\n"),
        ("[BitConverter]::ToUInt32($bytes, 4)", "(dotnet-check BitConverter.ToUInt32 2 $bytes 4; (((bytes -d --int32 ($bytes | skip 4 --keep-nulls | list)) + 4294967296) % 4294967296))\n"),
        ("[BitConverter]::ToString($bytes)", "($bytes | each { format \"{0:X2}\" $it } | join \"-\")\n"),
        ("[BitConverter]::IsLittleEndian", "(1 == 1)\n"),
        ("[Text.Encoding]::UTF8.GetBytes('x')", "(bytes --encoding utf8 \"x\")\n"),
        ("[Text.Encoding]::ASCII.GetBytes('x')", "(bytes --encoding ascii \"x\")\n"),
        ("[Text.Encoding]::Unicode.GetString($bytes)", "(bytes -d --encoding unicode $bytes)\n"),
        ("[Text.Encoding]::Default.GetString($bytes)", "(bytes -d --encoding utf8 $bytes)\n"),
        ("[Text.Encoding]::UTF8", "\"utf8\"\n"),
        ("[System.Text.UTF8Encoding]::new($false)", "\"utf8\"\n"),
        ("[System.Text.UnicodeEncoding]::new()", "\"unicode\"\n"),
        ("[guid]::NewGuid()", "(guid)\n"),
        ("[guid]::NewGuid().ToString('N')", "(guid --format \"N\")\n"),
        ("[guid]::NewGuid().ToString()", "(guid --format \"D\")\n"),
        // (The format is text, never code: it was written bare, so `N; rm -rf ~` ran rm)
        ("[guid]::NewGuid().ToString('N; rm -rf ~')", "(guid --format \"N; rm -rf ~\")\n"),
        ("[guid]::Parse($t)", "(dotnet-call Guid.Parse 1 str $t)\n"),
        ("[System.Security.Cryptography.SHA256]::Create()", "\"sha256\"\n"),
        ("[System.Security.Cryptography.SHA256]::Create().ComputeHash($bytes)", "(hash --bytes -a sha256 $bytes)\n"),
        ("[System.Security.Cryptography.SHA1]::HashData($bytes)", "(hash --bytes -a sha1 $bytes)\n"),
        ("[System.Security.Cryptography.MD5]::HashData($bytes)", "(hash --bytes -a md5 $bytes)\n"),
        ("[System.Security.Cryptography.HMACSHA256]::new($key)", "{Key: $key}\n"),
        ("[System.Security.Cryptography.HMACSHA512]::new()", "{Key: []}\n"),
    ]);
    refuses(&[
        ("[Convert]::ToInt64($t, 2)", "line 1: [Convert]::ToInt64() isn't translated"),
        ("[Text.Encoding]::UTF32.GetBytes('x')", "line 1: [text.encoding]::UTF32 isn't translated; line 1: the .GetBytes() method isn't translated"),
        ("[Text.Encoding]::UTF8.GetByteCount('x')", "line 1: the .GetByteCount() method isn't translated"),
    ]);
}

#[test]
fn static_dates_and_spans() {
    translates(&[
        ("[datetime]::Now", "(date)\n"),
        ("[datetime]::UtcNow", "(date -u)\n"),
        ("[datetime]::Today", "(date).date\n"),
        ("[datetime]::MinValue", "(date --parse \"0001-01-01\")\n"),
        ("[datetime]::MaxValue", "(date --parse \"9999-12-31T23:59:59\")\n"),
        ("[datetime]::Parse($t)", "(dotnet-call DateTime.Parse 1 date --parse $t)\n"),
        ("[datetime]::ParseExact($t, 'yyyy', $null)", "(dotnet-call DateTime.ParseExact 3 date --parse $t)\n"),
        ("[datetime]::DaysInMonth(2024, 2)", "(dotnet-check DateTime.DaysInMonth 2 2024 2; date-add --days -1 (date-add --months 1 (date --parse ((str 2024) + \"-\" + (format \"{0:D2}\" 2) + \"-01\")))).day\n"),
        ("[DateTimeOffset]::Now", "(date)\n"),
        ("[DateTimeOffset]::UtcNow", "(date -u)\n"),
        ("[DateTimeOffset]::FromUnixTimeSeconds($s)", "(date -u --unix $s)\n"),
        ("[timespan]::FromSeconds(5)", "(span --seconds 5)\n"),
        ("[timespan]::FromMinutes(5)", "(span --minutes 5)\n"),
        ("[timespan]::FromHours(5)", "(span --hours 5)\n"),
        ("[timespan]::FromDays(5)", "(span --days 5)\n"),
        ("[timespan]::FromMilliseconds(5)", "(span --ms 5)\n"),
        ("[timespan]::Parse('00:01:00')", "(dotnet-call TimeSpan.Parse 1 span \"00:01:00\")\n"),
        ("[timespan]::Zero", "(span)\n"),
    ]);
}

/// [WildcardPattern]'s Escape, Unescape and ContainsWildcardCharacters, by the characters ` * ? [ ] and the
/// backtick that escapes them.
#[test]
fn static_wildcard_pattern() {
    translates(&[
        ("[WildcardPattern]::Escape($p)", "((str $p) | replace -r '([`*?\\[\\]])' '`$1')\n"),
        ("[System.Management.Automation.WildcardPattern]::Unescape($p)", "((str $p) | replace -r '`([`*?\\[\\]])' '$1')\n"),
        ("[WildcardPattern]::ContainsWildcardCharacters($p)", "(str $p) =~ '(?:^|[^`])(?:``)*[*?\\[\\]]'\n"),
    ]);
}

/// A ProcessStartInfo's Environment is the program's whole environment, a dictionary its Remove and keys change
/// (2026-12-10: its Remove was read as text's, and what was set in it never reached the program).
#[test]
fn a_process_start_infos_environment_is_a_dictionary() {
    translates(&[(
        "$i = [System.Diagnostics.ProcessStartInfo]::new('tool')\n[void]$i.Environment.Remove('CI')\n$i.Environment['A'] = 'b'",
        "let i = {FileName: \"tool\", Arguments: \"\", ArgumentList: [], WorkingDirectory: \"\", UseShellExecute: false, RedirectStandardOutput: false, RedirectStandardError: false, CreateNoWindow: false, Environment: ({} + $env)}\ndotnet-target --check $i.Environment; var-set i \"Environment\" = ({} + ($i.Environment | pick --exclude \"CI\" \"*\"))\nlet i.Environment[\"A\"] = \"b\"\n",
    )]);
}

#[test]
fn static_processes_and_network() {
    translates(&[
        ("[System.Diagnostics.Process]::GetCurrentProcess()", "(ps --id $pid)\n"),
        ("[System.Diagnostics.Process]::GetProcessById(42)", "(dotnet-call Process.GetProcessById 1 ps --id 42)\n"),
        ("[System.Diagnostics.Process]::GetProcessesByName('pwsh')", "(ps --name \"pwsh\" 2> /dev/null | list)\n"),
        ("[System.Diagnostics.Process]::GetProcesses()", "(ps | list)\n"),
        ("[System.Diagnostics.Process]::Start('notepad')", "(dotnet-call Process.Start 1 start --no-shell --passthru \"notepad\")\n"),
        ("[System.Diagnostics.Process]::Start('notepad', 'a.txt')", "(dotnet-call Process.Start 2 start --no-shell --passthru \"notepad\" --args \"a.txt\")\n"),
        ("[System.Diagnostics.ProcessStartInfo]::new()", "{FileName: \"\", Arguments: \"\", ArgumentList: [], WorkingDirectory: \"\", UseShellExecute: false, RedirectStandardOutput: false, RedirectStandardError: false, CreateNoWindow: false, Environment: ({} + $env)}\n"),
        ("[System.Diagnostics.ProcessStartInfo]::new('cargo')", "{FileName: \"cargo\", Arguments: \"\", ArgumentList: [], WorkingDirectory: \"\", UseShellExecute: false, RedirectStandardOutput: false, RedirectStandardError: false, CreateNoWindow: false, Environment: ({} + $env)}\n"),
        ("[System.Diagnostics.ProcessStartInfo]::new('cargo', 'build')", "{FileName: \"cargo\", Arguments: \"build\", ArgumentList: [], WorkingDirectory: \"\", UseShellExecute: false, RedirectStandardOutput: false, RedirectStandardError: false, CreateNoWindow: false, Environment: ({} + $env)}\n"),
        ("[System.Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces()", "(net-interfaces | list)\n"),
        ("[System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)", "{Address: \"127.0.0.1\", Port: 0, LocalEndpoint: null}\n"),
        ("[System.Net.IPAddress]::Any", "\"0.0.0.0\"\n"),
        ("[System.Net.IPAddress]::IPv6Loopback", "\"::1\"\n"),
        ("[System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture", "$arch\n"),
        ("[System.Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture", "$arch\n"),
        ("[System.Runtime.InteropServices.RuntimeInformation]::OSDescription", "$os\n"),
        ("[System.Security.Principal.WindowsIdentity]::GetCurrent()", "{Name: (if $os == \"windows\" { $env.USERNAME } else { $env.USER })}\n"),
        ("([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)", "(is-admin)\n"),
    ]);
}

#[test]
fn static_collections_and_others() {
    translates(&[
        ("[System.Collections.Generic.List[string]]::new()", "(list --of 'System.Collections.Generic.List`1[System.String]')\n"),
        ("[System.Collections.Generic.List[string]]::new($items)", "($items | list --of 'System.Collections.Generic.List`1[System.String]')\n"),
        ("[System.Collections.Generic.List[int]]::new(10)", "(list --of 'System.Collections.Generic.List`1[System.Int32]')\n"),
        ("[System.Collections.Generic.Queue[string]]::new()", "(list --of 'System.Collections.Generic.Queue`1[System.String]')\n"),
        ("[System.Collections.Generic.Stack[string]]::new()", "(list --of 'System.Collections.Generic.Stack`1[System.String]')\n"),
        ("[System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)", "(list --of 'System.Collections.Generic.HashSet`1[System.String]')\n"),
        ("[System.Collections.Generic.Dictionary[string,int]]::new()", "{}\n"),
        ("[System.Collections.Hashtable]::new()", "{}\n"),
        ("[System.Text.StringBuilder]::new()", "\"\"\n"),
        ("[System.Text.StringBuilder]::new('start')", "(str \"start\")\n"),
        ("[System.Text.StringBuilder]::new(256)", "\"\"\n"),
        ("[System.Collections.ArrayList]::new()", "(list --of \"System.Collections.ArrayList\")\n"),
        ("[Array]::IndexOf($a, 1)", "(index-of 1 $a)\n"),
        ("[Array]::Empty()", "[]\n"),
        ("[array]::Sort($a)", "var-set a = ($a | sort --keep-nulls | list)\n"),
        ("[array]::Reverse($a)", "var-set a = ($a | reverse | list)\n"),
        ("[Array]::Sort($a, [StringComparer]::Ordinal)", "var-set a = ($a | sort --keep-nulls --ordinal | list)\n"),
        ("[array]::Sort($a.Items)", "var-set a \"Items\" = ($a.Items | sort --keep-nulls | list)\n"),
        ("[scriptblock]::Create('1 + 1')", "(dotnet-call ScriptBlock.Create 1 ps-block \"1 + 1\")\n"),
        ("[scriptblock]::Create(\"$Command 2>&1\")", "{ run $command 2>&1 }\n"),
        ("[scriptblock]::Create(\"$Command\")", "{ run $command }\n"),
        ("[System.Globalization.CultureInfo]::InvariantCulture", "\"\"\n"),
        ("[cultureinfo]::CurrentCulture", "\"\"\n"),
        ("[System.IO.UnixFileMode]::UserRead", "256\n"),
        ("[System.IO.UnixFileMode]::UserWrite", "128\n"),
        ("[System.IO.UnixFileMode]::UserExecute", "64\n"),
        ("[System.IO.UnixFileMode]::GroupRead", "32\n"),
        ("[System.IO.UnixFileMode]::GroupWrite", "16\n"),
        ("[System.IO.UnixFileMode]::GroupExecute", "8\n"),
        ("[System.IO.UnixFileMode]::OtherRead", "4\n"),
        ("[System.IO.UnixFileMode]::OtherWrite", "2\n"),
        ("[System.IO.UnixFileMode]::OtherExecute", "1\n"),
        ("[System.IO.UnixFileMode]::SetUser", "2048\n"),
        ("[System.IO.UnixFileMode]::SetGroup", "1024\n"),
        ("[System.IO.UnixFileMode]::StickyBit", "512\n"),
        ("[System.IO.UnixFileMode]::None", "0\n"),
        ("[StringComparison]::OrdinalIgnoreCase", "\"OrdinalIgnoreCase\"\n"),
        ("[StringComparer]::Ordinal", "\"Ordinal\"\n"),
        ("[StringSplitOptions]::RemoveEmptyEntries", "\"RemoveEmptyEntries\"\n"),
        ("[EnvironmentVariableTarget]::User", "\"User\"\n"),
        ("[System.Text.RegularExpressions.RegexOptions]::Multiline", "\"Multiline\"\n"),
        ("[int]::MaxValue", "2147483647\n"),
        ("[int]::MinValue", "-2147483648\n"),
        ("[int32]::MaxValue", "2147483647\n"),
        ("[long]::MaxValue", "9223372036854775807\n"),
        ("[int64]::MaxValue", "9223372036854775807\n"),
        ("[double]::MaxValue", "1.7976931348623157e308\n"),
        ("[math]::PI", "3.141592653589793\n"),
        ("[math]::E", "2.718281828459045\n"),
        ("[string]::Empty", "\"\"\n"),
        ("[IO.Path]::PathSeparator", "(if $os == \"windows\" { \";\" } else { \":\" })\n"),
        ("[IO.Path]::DirectorySeparatorChar", "(if $os == \"windows\" { \"\\\\\" } else { \"/\" })\n"),
        ("[System.IO.Path]::DirectorySeparatorChar", "(if $os == \"windows\" { \"\\\\\" } else { \"/\" })\n"),
        ("[Path]::DirectorySeparatorChar", "(if $os == \"windows\" { \"\\\\\" } else { \"/\" })\n"),
    ]);
    refuses(&[
        ("[datetime]::Epoch", "line 1: [datetime]::Epoch isn't translated"),
        ("[Foo.Bar]::Baz()", "line 1: [Foo.Bar]::Baz() isn't translated"),
        ("[Foo.Bar]::Baz", "line 1: [foo.bar]::Baz isn't translated"),
    ]);
}

#[test]
fn members_of_values() {
    translates(&[
        ("$f.FullName", "$f.path\n"),
        ("$f.Name", "$f.name\n"),
        ("$f.BaseName", "$f.stem\n"),
        ("$f.Extension", "$f.ext\n"),
        ("$f.DirectoryName", "$f.dir\n"),
        ("$f.LastWriteTime", "$f.modified\n"),
        ("$f.PSIsContainer", "$f.is_dir\n"),
        ("$f.Length", "$f.length\n"),
        ("$l.Count", "$l.count\n"),
        ("$h.Keys", "$h.keys\n"),
        ("$h.Values", "$h.values\n"),
        ("$o.Other", "$o.Other\n"),
        ("$o.'a b'", "$o[\"a b\"]\n"),
        ("$o.\"$k\"", "$o[\"$k\"]\n"),
        ("$o.$k", "$o[$k]\n"),
        ("$f.Parent", "(stat $f.dir)\n"),
        ("$f.Parent.FullName", "$f.dir\n"),
        ("$f.Parent.Name", "(basename $f.dir)\n"),
        ("$f.Parent.Parent", "(stat (stat $f.dir).dir)\n"),
        ("$f.Directory.Parent.FullName", "(stat $f.dir).dir\n"),
        ("$PWD.Path", "(pwd)\n"),
        ("(Get-Location).Path", "(pwd)\n"),
        ("$MyInvocation.MyCommand.Path", "$scriptpath\n"),
        ("$MyInvocation.MyCommand.Definition", "$scriptpath\n"),
        ("$MyInvocation.MyCommand.Source", "$scriptpath\n"),
        ("$MyInvocation.MyCommand.Name", "(basename $scriptpath)\n"),
        ("$MyInvocation.MyCommand", "$scriptpath\n"),
        ("$p.ExitCode", "(proc-exit $p)\n"),
        ("$p.HasExited", "(proc-exited $p)\n"),
        ("$t.Result", "(task-result $t)\n"),
        ("$p.ProcessorAffinity", "(proc-affinity $p)\n"),
        ("$p.ProcessorAffinity = 3", "proc-affinity --set (3) $p\n"),
        ("$x.GetType().Name", "(type-name (dotnet-target $x))\n"),
        ("$x.GetType().FullName", "(type-name --full (dotnet-target $x))\n"),
        ("$PSStyle.Foreground.Red", "\"\\e[31m\"\n"),
        ("$PSStyle.Foreground.BrightBlue", "\"\\e[94m\"\n"),
        ("$PSStyle.Background.Green", "\"\\e[42m\"\n"),
        ("$PSStyle.Background.BrightWhite", "\"\\e[107m\"\n"),
        ("$PSStyle.Reset", "\"\\e[0m\"\n"),
        ("$PSStyle.Bold", "\"\\e[1m\"\n"),
        ("$PSStyle.BoldOff", "\"\\e[22m\"\n"),
        ("$PSStyle.Dim", "\"\\e[2m\"\n"),
        ("$PSStyle.DimOff", "\"\\e[22m\"\n"),
        ("$PSStyle.Italic", "\"\\e[3m\"\n"),
        ("$PSStyle.ItalicOff", "\"\\e[23m\"\n"),
        ("$PSStyle.Underline", "\"\\e[4m\"\n"),
        ("$PSStyle.UnderlineOff", "\"\\e[24m\"\n"),
        ("$PSStyle.Blink", "\"\\e[5m\"\n"),
        ("$PSStyle.BlinkOff", "\"\\e[25m\"\n"),
        ("$PSStyle.Reverse", "\"\\e[7m\"\n"),
        ("$PSStyle.ReverseOff", "\"\\e[27m\"\n"),
        ("$PSStyle.Hidden", "\"\\e[8m\"\n"),
        ("$PSStyle.HiddenOff", "\"\\e[28m\"\n"),
        ("$PSStyle.Strikethrough", "\"\\e[9m\"\n"),
        ("$PSStyle.StrikethroughOff", "\"\\e[29m\"\n"),
        ("$PSStyle.Formatting.Error", "\"\\e[31;1m\"\n"),
        ("$PSStyle.Formatting.Warning", "\"\\e[33;1m\"\n"),
        ("$PSStyle.Formatting.Verbose", "\"\\e[33;1m\"\n"),
        ("$PSStyle.Formatting.Debug", "\"\\e[33;1m\"\n"),
        ("$PSStyle.Formatting.TableHeader", "\"\\e[32;1m\"\n"),
        ("$PSStyle.Formatting.FormatAccent", "\"\\e[32;1m\"\n"),
        ("$PSStyle.Formatting.ErrorAccent", "\"\\e[36;1m\"\n"),
        ("$PSStyle.Formatting.Other", "\"\"\n"),
        ("$PSStyle.Foreground.Pink", "\"\"\n"),
        ("$PSStyle.Background.Pink", "\"\"\n"),
        ("$PSStyle.Other", "\"\"\n"),
        ("$PSStyle.Foreground.Red.Length", "(\"\\e[31m\").length\n"),
        ("$PSStyle.OutputRendering = 'PlainText'", "set +ps-colors\n"),
        ("$PSStyle.OutputRendering = 'Ansi'", "set ps-colors\n"),
        ("$PSStyle.Formatting.Error = 'x'", ""),
    ]);
    refuses(&[
        ("$MyInvocation.MyCommand.Module", "line 1: $MyInvocation.MyCommand.Module isn't translated"),
        ("$x.GetType().BaseType", "line 1: .GetType().basetype isn't translated"),
    ]);
}

#[test]
fn string_methods() {
    translates(&[
        ("$s.Trim()", "((dotnet-target --method Trim $s) | trim)\n"),
        ("$s.Trim('x')", "((dotnet-target --method Trim $s) | trim \"x\")\n"),
        ("$s.Trim('x', 'y')", "((dotnet-target --method Trim $s) | trim \"xy\")\n"),
        ("$s.TrimStart()", "((dotnet-target --method TrimStart $s) | trim-start)\n"),
        ("$s.TrimStart('x', 'y')", "((dotnet-target --method TrimStart $s) | trim-start \"xy\")\n"),
        ("$s.TrimEnd()", "((dotnet-target --method TrimEnd $s) | trim-end)\n"),
        ("$s.TrimEnd('/', '\\')", "((dotnet-target --method TrimEnd $s) | trim-end '/\\')\n"),
        ("$s.ToLower()", "((dotnet-target --method ToLower $s) | lower)\n"),
        ("$s.ToLowerInvariant()", "((dotnet-target --method ToLowerInvariant $s) | lower)\n"),
        ("$s.ToUpper()", "((dotnet-target --method ToUpper $s) | upper)\n"),
        ("$s.ToUpperInvariant()", "((dotnet-target --method ToUpperInvariant $s) | upper)\n"),
        ("$s.Contains('x')", "((dotnet-target $s) | contains \"x\")\n"),
        ("$s.StartsWith('x')", "((dotnet-target --method StartsWith $s) | starts-with \"x\")\n"),
        ("$s.EndsWith('x')", "((dotnet-target --method EndsWith $s) | ends-with \"x\")\n"),
        ("$s.StartsWith('x', 'OrdinalIgnoreCase')", "((dotnet-target --method StartsWith $s) | starts-with -i \"x\")\n"),
        ("$s.EndsWith('x', [StringComparison]::OrdinalIgnoreCase)", "((dotnet-target --method EndsWith $s) | ends-with -i \"x\")\n"),
        ("$s.StartsWith('x', [StringComparison]::Ordinal)", "((dotnet-target --method StartsWith $s) | starts-with \"x\")\n"),
        ("$s.Replace('a', 'b')", "(dotnet-string Replace $s \"a\" \"b\")\n"),
        ("$s.Split()", "((dotnet-target --method Split $s) | split | list)\n"),
        ("$s.Split(',')", "((dotnet-target --method Split $s) | split \",\" | list)\n"),
        ("$s.Split(',', [StringSplitOptions]::RemoveEmptyEntries)", "((dotnet-target --method Split $s) | split \",\" | where { $it != \"\" } | list)\n"),
        ("$s.Split(',', 'RemoveEmptyEntries')", "((dotnet-target --method Split $s) | split \",\" | where { $it != \"\" } | list)\n"),
        ("$s.Split(',', [StringSplitOptions]::None)", "((dotnet-target --method Split $s) | split \",\" | list)\n"),
        ("$s.Split(',', 2)", "((dotnet-target --method Split $s) | split --count 2 \",\" | list)\n"),
        ("$s.Substring(1)", "(dotnet-string Substring $s 1)\n"),
        ("$s.Substring(1, 2)", "(dotnet-string Substring $s 1 2)\n"),
        ("$s.IndexOf('x')", "((dotnet-target $s) | index-of \"x\")\n"),
        ("$s.IndexOf('x', 2)", "(dotnet-string IndexOf $s \"x\" 2)\n"),
        ("$s.LastIndexOf('x')", "((dotnet-target $s) | index-of --last \"x\")\n"),
        ("$s.ToString()", "(str (dotnet-target $s))\n"),
        ("$n.ToString('N2')", "(dotnet-call Value.ToString 1 format \"{0:N2}\" (dotnet-target $n))\n"),
        ("$n.ToString('N2', $culture)", "(dotnet-call Value.ToString 2 format \"{0:N2}\" (dotnet-target $n))\n"),
        ("$n.ToString([cultureinfo]::InvariantCulture)", "(str (dotnet-target $n))\n"),
        ("$n.ToString($format)", "(dotnet-call Value.ToString 1 format (\"{0:\" + $format + \"}\") (dotnet-target $n))\n"),
        ("$s.PadLeft(5)", "(dotnet-string PadLeft $s 5)\n"),
        ("$s.PadRight(5)", "(dotnet-string PadRight $s 5)\n"),
        ("$s.Equals('x')", "(dotnet-target $s) == \"x\"\n"),
        ("$h.ContainsKey('x')", "\"x\" ini (dotnet-target $h)\n"),
        ("$h.GetEnumerator()", "(entries (dotnet-target $h))\n"),
        ("$s.IsNullOrEmpty()", "(str (dotnet-target $s)) == \"\"\n"),
        ("$s.Remove(2)", "(dotnet-string Remove $s 2)\n"),
        ("$s.Remove(1, 2)", "(dotnet-string Remove $s 1 2)\n"),
        ("$s.Insert(1, 'x')", "dotnet-target --check $s; dotnet-string Insert $s (1) \"x\"\n"),
        ("$s.CompareTo('x')", "(if (dotnet-target $s) == \"x\" { 0 } else if (dotnet-target $s) < \"x\" { -1 } else { 1 })\n"),
        ("$s.ToCharArray()", "(chars (dotnet-target $s))\n"),
        ("$s.Normalize()", "(dotnet-target $s)\n"),
        ("$s.Clone()", "(clone (dotnet-target $s))\n"),
        ("$l.ToArray()", "(clone --to-array (dotnet-target $l))\n"),
        ("$i.GetIPProperties()", "(dotnet-target $i)\n"),
        ("(Get-Culture).TextInfo.ToTitleCase($s)", "(title-case $s)\n"),
        ("$l.ForEach({ $_ * 2 })", "((list $l) | each { $it * 2 })\n"),
        ("$l.Where({ $_ -gt 1 })", "((list $l) | where { $it > 1 } | list)\n"),
        ("$sb.Invoke()", "(run (dotnet-target $sb))\n"),
        ("$sb.Invoke(1, 'two')", "(run (dotnet-target $sb) (1) \"two\")\n"),
        ("$sb.InvokeReturnAsIs()", "(run (dotnet-target $sb))\n"),
        ("$x.GetType()", "(type-name --full (dotnet-target $x))\n"),
    ]);
    refuses(&[
        ("$x.Frobnicate()", "line 1: the .Frobnicate() method isn't translated"),
    ]);
}

#[test]
fn date_and_process_methods() {
    translates(&[
        ("$d.AddSeconds(1)", "(date-add --seconds 1 (dotnet-target $d))\n"),
        ("$d.AddMinutes(1)", "(date-add --minutes 1 (dotnet-target $d))\n"),
        ("$d.AddHours(1)", "(date-add --hours 1 (dotnet-target $d))\n"),
        ("$d.AddDays(1)", "(date-add --days 1 (dotnet-target $d))\n"),
        ("$d.AddMonths(1)", "(date-add --months 1 (dotnet-target $d))\n"),
        ("$d.AddYears(1)", "(date-add --years 1 (dotnet-target $d))\n"),
        ("$d.AddMilliseconds(1)", "(date-add --ms 1 (dotnet-target $d))\n"),
        ("(Get-Date).Add($span)", "((dotnet-target (date)) + $span)\n"),
        ("$d.Subtract($e)", "((dotnet-target $d) - $e)\n"),
        ("$d.ToUniversalTime()", "(date -u (dotnet-target $d))\n"),
        ("$d.ToLocalTime()", "(date (dotnet-target $d))\n"),
        ("$d.ToShortDateString()", "(format \"{0:d}\" (dotnet-target $d))\n"),
        ("$d.ToLongDateString()", "(format \"{0:D}\" (dotnet-target $d))\n"),
        ("$d.ToShortTimeString()", "(format \"{0:t}\" (dotnet-target $d))\n"),
        ("$d.ToFileTime()", "((date -u (dotnet-target $d)).ticks - 504911232000000000)\n"),
        ("$d.ToUnixTimeSeconds()", "(dotnet-target $d).unix\n"),
        ("$d.ToUnixTimeMilliseconds()", "((date -u (dotnet-target $d)).ticks / 10000 - 62135596800000)\n"),
        ("$p.Kill()", "(kill (dotnet-target $p))\n"),
        ("$p.Kill($true)", "(kill (dotnet-target $p))\n"),
        ("$p.CloseMainWindow()", "(kill (dotnet-target $p))\n"),
        ("$p.WaitForExit()", "(wait-pid (dotnet-target $p))\n"),
        ("$p.WaitForExit(5000)", "(wait-pid --timeout (5000 / 1000) (dotnet-target $p) 2> /dev/null; $? == 0)\n"),
        ("$p.Refresh()", "null\n"),
        ("$p.Dispose()", "null\n"),
        ("$p.Close()", "null\n"),
        ("$w.Flush()", "null\n"),
        ("$p.StandardOutput.ReadToEnd()", "(proc-output $p)\n"),
        ("$p.StandardError.ReadToEnd()", "(proc-output --errors $p)\n"),
        ("$p.StandardOutput.ReadToEndAsync()", "{Task: \"output\", Process: $p}\n"),
        ("$p.StandardError.ReadToEndAsync()", "{Task: \"errors\", Process: $p}\n"),
        ("$d = Get-Date\n$d.Add($span)", "let d = date\n($d + $span)\n"),
        ("$d = [datetime]'2026-01-01'\n$d.Add($span)", "let d = (date --parse \"2026-01-01\")\n($d + $span)\n"),
        ("$d = [datetime]::Parse('2026-01-01')\n$d.Add($span)", "let d = (dotnet-call DateTime.Parse 1 date --parse \"2026-01-01\")\n($d + $span)\n"),
        ("$d = [datetime]::Now\n$d.Add($span)", "let d = (date)\n($d + $span)\n"),
        ("$d = Get-Date -Format o\n$d.Add($span)", "let d = date | date --format o\ndotnet-target --check $d; var-set d += ([$span])\n"),
    ]);
}

#[test]
fn listeners_and_shortcuts() {
    translates(&[
        ("$l = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)\n$l.Start()\n$l.LocalEndpoint.Port\n$l.Stop()", "let l = {Address: \"127.0.0.1\", Port: 0, LocalEndpoint: null}\nlet l.LocalEndpoint = {Port: (if $l.Port == 0 { free-port } else { $l.Port })}\n$l.LocalEndpoint.Port\n"),
        ("$shell = New-Object -ComObject WScript.Shell\n$link = $shell.CreateShortcut('a.lnk')\n$link.TargetPath = 'x'\n$link.Save()", "let shell = echo ({ComObject: \"WScript.Shell\"})\nlet link = {ShortcutPath: \"a.lnk\", TargetPath: \"\", Arguments: \"\", WorkingDirectory: \"\", IconLocation: \"\", Description: \"\"}\nlet link.TargetPath = \"x\"\nshortcut $link\n"),
    ]);
    refuses(&[
        ("$l = New-Object System.Net.Sockets.TcpListener 0", "line 1: New-Object System.Net.Sockets.TcpListener isn't translated"),
        ("[System.Net.Sockets.TcpListener]::new()", "line 1: [System.Net.Sockets.TcpListener]::new() isn't translated"),
    ]);
}

#[test]
fn regexes_kept_in_variables() {
    translates(&[
        ("$r = [regex]'a(\\d)'\n$r.Match($t)\n$r.Matches($t)\n$r.IsMatch($t)\n$r.Replace($t, 'b')\n$r.Split($t)", "let r = (str 'a(\\d)')\n(regex-match $r $t)\n(regex-match -a $r $t)\n$t =~ $r\n($t | replace -r $r \"b\")\n($t | split -r $r | list)\n"),
        ("$r = [regex]::new('a', 'IgnoreCase')\n$r.Match($t)\n$r.IsMatch($t)\n$r.Replace($t, 'b')\n$r.Split($t)", "let r = (dotnet-call Regex..ctor 2 str (\"(?i)\" + \"a\"))\n(regex-match $r $t)\n$t =~ $r\n($t | replace -r $r \"b\")\n($t | split -r $r | list)\n"),
        ("[regex]::new('a', 'IgnoreCase').IsMatch($t)", "$t =~ (\"(?i)\" + \"a\")\n"),
        ("[regex]::new('a').Replace($t, 'b', 2)", "($t | replace -r --count 2 \"a\" \"b\")\n"),
        ("[regex]::Match($t, 'a', [System.Text.RegularExpressions.RegexOptions]::IgnoreCase -bor [System.Text.RegularExpressions.RegexOptions]::Multiline)", "(dotnet-call Regex.Match 3 regex-match -i \"a\" $t)\n"),
        ("[regex]::Replace($t, 'a', { \"x$y\" })", "($t | replace -r --text \"a\" \"x$y\")\n"),
    ]);
    refuses(&[
        ("([regex]'a').Match($t, 1)", "line 1: the .Match() method isn't translated"),
        ("(if ($x) { [regex]'a' }).Match($t)", "line 1: the .Match() method isn't translated"),
        ("[regex]::new()", "line 1: [regex]::new() isn't translated"),
        ("[regex]::Replace($t, 'a', { \"x$_\" })", "line 1: [regex]::Replace() with a block that uses the match isn't translated"),
        ("[regex]::Replace($t, 'a', { \"x$(1)\" })", "line 1: [regex]::Replace() with a block that uses the match isn't translated"),
        ("[regex]::Replace($t, 'a', { 'b'; 'c' })", "line 1: [regex]::Replace() with a block that uses the match isn't translated"),
    ]);
}

#[test]
fn script_blocks_made_from_text() {
    translates(&[
        ("[scriptblock]::Create(\"$Command extra\")", "(dotnet-call ScriptBlock.Create 1 ps-block \"$command extra\")\n"),
        ("[scriptblock]::Create(\"$global:Command 2>&1\")", "(dotnet-call ScriptBlock.Create 1 ps-block \"$command 2>&1\")\n"),
        ("[scriptblock]::Create(\"$Command 2>&1 3>&1\")", "{ run $command 2>&1 }\n"),
    ]);
}

#[test]
fn collections_kept_in_variables() {
    translates(&[
        ("$sb = [System.Text.StringBuilder]::new()\n$sb.Append('a').Append('b').Append('c') | Out-Null", "let sb = \"\"\ndotnet-target --check $sb; var-set sb += ((str \"a\")); var-set sb += ((str \"b\")); var-set sb += ((str \"c\"))\n"),
        ("$sb = [System.Text.StringBuilder]::new()\n[void]$sb.AppendLine()\n[void]$sb.Insert(0, 'x')\n[void]$sb.Clear()\n$sb.ToString()", "let sb = \"\"\ndotnet-target --check $sb; var-set sb += (\"\\n\")\ndotnet-target --check $sb; var-set sb = ((dotnet-string Insert-builder $sb (0) \"x\"))\ndotnet-target --check $sb; var-set sb = (\"\")\n$sb\n"),
        ("$set = [System.Collections.Generic.HashSet[string]]::new()\n[void]$set.Add('x')\n$set.Add('y')\n$set.Contains('x')\n[void]$set.Remove('x')\n$set.Remove('y')\n$set.ToArray()\n$set.Clear()", "let set = (list --of 'System.Collections.Generic.HashSet`1[System.String]')\ndotnet-target --check $set; var-add-unique set \"x\" | ignore\n(var-add-unique set \"y\")\n\"x\" in $set\ndotnet-target --check $set; var-remove set \"x\" | ignore\n(var-remove set \"y\")\n(clone --to-array $set)\ndotnet-target --check $set; var-set set = ([])\n"),
        ("$ci = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)\n[void]$ci.Add('x')\n$ci.Contains('X')\n[void]$ci.Remove('X')", "let ci = (list --of 'System.Collections.Generic.HashSet`1[System.String]')\ndotnet-target --check $ci; var-add-unique -i ci \"x\" | ignore\n\"X\" ini $ci\ndotnet-target --check $ci; var-remove -i ci \"X\" | ignore\n"),
        ("$s = [System.Collections.Generic.Stack[int]]::new()\n$s.Push(1)\n[void]$s.Pop()\n$s.Pop()\n$s.Peek()\n$s.Contains(1)\n$s.Clear()", "let s = (list --of 'System.Collections.Generic.Stack`1[System.Int32]')\ndotnet-target --check $s; var-set s += ([1])\ndotnet-target --check $s; dotnet-call Stack.Pop 0 var-pop s | ignore\n(dotnet-call Stack.Pop 0 var-pop s)\n(dotnet-list Peek-stack $s)\n1 in $s\ndotnet-target --check $s; var-set s = ([])\n"),
        ("$q = [System.Collections.Generic.Queue[int]]::new()\n$q.Enqueue(1)\n[void]$q.Dequeue()\n$q.Dequeue()\n$q.Peek()\n$q.ToArray()", "let q = (list --of 'System.Collections.Generic.Queue`1[System.Int32]')\ndotnet-target --check $q; var-set q += ([1])\ndotnet-target --check $q; dotnet-call Queue.Dequeue 0 var-shift q | ignore\n(dotnet-call Queue.Dequeue 0 var-shift q)\n(dotnet-list Peek-queue $q)\n(clone --to-array $q)\n"),
        ("$l = [System.Collections.Generic.List[int]]::new()\n$l.Add(1)\n$l.AddRange(@(2, 3))\n$l.Insert(0, 9)\n$l.RemoveAt(0)\n$l.Remove(1)\n[void]$l.Remove(2)\n$l.IndexOf(3)\n$l.Contains(3)\n$l.Sort()\n$l.Reverse()\n$l.Clear()", "let l = (list --of 'System.Collections.Generic.List`1[System.Int32]')\ndotnet-target --check $l; var-set l += ([1])\ndotnet-target --check $l; var-set l += (([2, 3] | list))\ndotnet-target --check $l; dotnet-list Insert $l (0) (9)\ndotnet-target --check $l; dotnet-list RemoveAt $l (0)\n(var-remove l 1)\ndotnet-target --check $l; var-remove l 2 | ignore\n(index-of 3 $l)\n3 in $l\ndotnet-target --check $l; var-set l = (($l | sort --keep-nulls | list))\ndotnet-target --check $l; var-set l = (($l | reverse | list))\ndotnet-target --check $l; var-set l = ([])\n"),
        ("$al = [System.Collections.ArrayList]::new()\n$al.Add('a')\n$x = $al.Add('b')\n$al.Remove('a')", "let al = (list --of \"System.Collections.ArrayList\")\n(var-set al += ([\"a\"]); $al.count - 1)\nlet x = (var-set al += ([\"b\"]); $al.count - 1)\ndotnet-target --check $al; var-remove al \"a\" | ignore\n"),
        ("$d = [System.Collections.Generic.Dictionary[string,int]]::new()\n$d.Add('a', 1)\n$d.ContainsKey('a')\n$d.ContainsValue(1)\n$d.Remove('a')\n$x = $d.Remove('a')\n$d.Clear()", "let d = {}\ndotnet-target --check $d; dotnet-list Add-dictionary $d \"a\" (1)\n\"a\" ini $d\n1 in $d.values\n(\"a\" ini $d; var-set d = ({} + ($d | pick --exclude \"a\" \"*\")))\nlet x = (\"a\" ini $d; var-set d = ({} + ($d | pick --exclude \"a\" \"*\")))\ndotnet-target --check $d; var-set d = ({})\n"),
        ("$h = @{}\n$h.Add('a', 1)\n$h.Remove('a')\n$x = $h.Remove('a')", "let h = {}\ndotnet-target --check $h; dotnet-list Add-hashtable $h \"a\" (1)\ndotnet-target --check $h; var-set h = ({} + ($h | pick --exclude \"a\" \"*\"))\nlet x = (var-set h = ({} + ($h | pick --exclude \"a\" \"*\")))\n"),
        ("$sha = [System.Security.Cryptography.SHA256]::Create()\n$sha.ComputeHash($bytes)\n$sha.Dispose()", "let sha = \"sha256\"\n(hash --bytes -a sha256 $bytes)\nnull\n"),
        ("$hmac = [System.Security.Cryptography.HMACSHA256]::new($key)\n$hmac.ComputeHash($bytes)", "let hmac = {Key: $key}\n(hash --bytes -a hmacsha256 --key $hmac.Key $bytes)\n"),
        ("$hmac = New-Object System.Security.Cryptography.HMACSHA256\n$hmac.Key = $key\n$hmac.ComputeHash($bytes)", "let hmac = echo ({Key: []})\nlet hmac.Key = $key\n(hash --bytes -a hmacsha256 --key $hmac.Key $bytes)\n"),
        ("$od = New-Object System.Collections.Specialized.OrderedDictionary\n$od['a'] = 1", "let od = from-json \"{}\"\nlet od[\"a\"] = 1\n"),
        ("$x = New-Object System.Collections.Generic.List[string]\n$x.Add('a')", "let x = list --of 'System.Collections.Generic.List`1[System.String]'\ndotnet-target --check $x; var-set x += ([\"a\"])\n"),
        ("$x = [System.Collections.Generic.List[int]]@(1, 2)\n$x.Add(3)", "let x = ([1, 2] | list --of 'System.Collections.Generic.List`1[System.Int32]')\ndotnet-target --check $x; var-set x += ([3])\n"),
        ("$x = [System.Collections.Generic.List[int]]::new()\n$x = 5\n$x.Add(3)", "let x = (list --of 'System.Collections.Generic.List`1[System.Int32]')\nlet x = 5\ndotnet-target --check $x; var-set x += ([3])\n"),
        ("$m = @{}\n$m = 'other'\n$m.Remove('a')", "let m = {}\nlet m = \"other\"\ndotnet-target --check $m; var-set m = ({} + ($m | pick --exclude \"a\" \"*\"))\n"),
        ("function F([System.Collections.Generic.List[int]]$items) { $items.Add(1) }", "fn F(items) {\n    dotnet-target --check $items; var-set items += ([1])\n}\n"),
        ("function F([ref]$r) { $r.Value = 1; $r.Value }", "fn F(r) {\n    ref-set $r (1)\n    (ref-get $r)\n}\n"),
    ]);
}

#[test]
fn functions_that_change_what_they_are_given() {
    translates(&[
        ("function F($p) { foreach ($i in 1) { }; for ($i = 0; $i -lt 1; $i++) { }; while ($p.X) { break }; do { } until ($true); switch ($p.Y) { 1 { } }; try { } catch { } finally { }; $v = if ($x) { 1 }; @{ a = 1 }; @(1, 2); $a ? $b : $c; Write-Host -NoNewline $p; return $p }\nF $z", "fn F(p) {\n    for i in 1 { }\n    for i in (range --up 0 (1 - 1)) { }\n    while $p.X {\n        break\n    }\n    loop {\n        if true { break }\n    }\n    for ps_switch1 in ($p.Y | list) {\n        if (str $ps_switch1) eqi (str 1) { }\n    }\n    try { } catch { } finally { }\n    let v = (if $x {\n        1\n    })\n    {a: 1}\n    [1, 2]\n    (if $a { $b } else { $c })\n    print -n $p\n    return $p\n}\nF $z\n"),
        ("function F($p) { for ($p.Add(1); $false; ) { } }\nF $z", "fn F(p) {\n    dotnet-target --check $p; var-set p += ([1])\n    let ps_first1 = true\n    loop {\n        let ps_first1 = false\n        if !(false) { break }\n    }\n}\nF $z\n"),
        ("function F($p) { try { $p.Add(1) } finally { } }\nF $z", "fn F(p) {\n    try {\n        dotnet-target --check $p; var-set p += ([1])\n    } finally { }\n}\nF $z\n"),
        ("function F($p) { $v = if ($x) { $p.Add(1) } }\nF $z", "fn F(p) {\n    let v = (if $x {\n        dotnet-target --check $p; var-set p += ([1])\n    })\n}\nF $z\n"),
        ("function F($p) { $p.Items.Remove(1) }\nF -p $z", "fn F(p) {\n    (dotnet-string Remove $p.Items 1)\n}\nF --p $z\n"),
        ("function F($p) { begin { $p.Add(1) } }\nF $z", "fn F(p) {\n    dotnet-target --check $p; var-set p += ([1])\n}\nF $z\n"),
        ("function F($p, [switch]$s) { $p.Add(1) }\nF $z -s", "fn F(p, --s) {\n    dotnet-target --check $p; var-set p += ([1])\n}\nF $z --s\n"),
        ("function F($p) { $p.Add(1) }\nF $global:z", "fn F(p) {\n    dotnet-target --check $p; var-set p += ([1])\n}\nF $z\n"),
        // (A StringBuilder is text in Proxy Terminal, not shared, so one a function appends to is passed by reference)
        ("function F([System.Text.StringBuilder]$sb) { [void]$sb.Append('x') }\nF $b", "fn F(sb) {\n    let ps_ref_sb = $sb; let sb = (ref-get $sb)\n    try {\n        dotnet-target --check $sb; var-set sb += ((str \"x\"))\n    } finally { ref-set $ps_ref_sb $sb }\n}\nF (ref-make \"b\")\n"),
    ]);
    refuses(&[
        ("function F($p) { foreach ($i in $p.Add(1)) { } }\nF $z", "line 1: the .Add() method isn't translated"),
        ("function F($p) { while ($p.Add(1)) { } }\nF $z", "line 1: the .Add() method isn't translated"),
        ("function F($p) { switch ($p.Add(1)) { } }\nF $z", "line 1: the .Add() method isn't translated"),
        ("function F($p) { @(1, $p.Add(1)) }\nF $z", "line 1: the .Add() method isn't translated"),
        ("function F($p) { @{ a = $p.Add(1) } }\nF $z", "line 1: the .Add() method isn't translated"),
        ("function F($p) { $x ? $p.Add(1) : 2 }\nF $z", "line 1: the .Add() method isn't translated"),
        ("function F($p) { throw $p.Add(1) }\nF $z", "line 1: the .Add() method isn't translated"),
        ("function F($p) { $p.Add(1) }\nF $_", "line 2: $_ outside Where-Object, ForEach-Object or catch isn't translated"),
    ]);
}

/// A temporary folder made with CreateTempSubdirectory is a folder's value, whose FullName and Name are its path's
/// (2026-12-10: its .FullName was null, so the scripts' tests made their files at no path).
#[test]
fn a_temporary_folder_made_is_a_folder_with_its_full_name() {
    let dir = crate::testing::temp_dir("dotnet-temp");
    let script = format!("$env:TMPDIR = '{}'\n$made = [System.IO.Directory]::CreateTempSubdirectory('pre-')\n$path = $made.FullName\n(Test-Path -LiteralPath $path -PathType Container), $made.Name.StartsWith('pre-'), (Split-Path $path -Parent)\n", crate::value::path_text(&dir));
    assert_eq!(super::tests::ran(&dir, &script), format!("true\ntrue\n{}\n", crate::value::path_text(&dir)));
}

/// Insert on a variable of a kind the translation doesn't know was always a list's, so text's Insert (which gives the
/// new text and leaves the variable as it was) changed the variable into a list of its characters and the item.
#[test]
fn insert_is_texts_or_a_lists_as_the_value_is() {
    super::tests::ran_as_pwsh(
        "$s = 'abc'\n$s.Insert(1, 'x')\n$s\nfunction F($v) { $v.Insert(0, 'z') }\nF 'text'\n$list = [System.Collections.Generic.List[string]]::new()\n$list.Add('a')\nfunction G($v) { $v.Insert(0, 'z'); $v.Count }\nG $list\n$list -join ','",
        "axbc\nabc\nztext\n2\nz,a\n",
    );
}

/// A collection in a property or an item is changed where it is (`var-set` with its keys), so a variable holding the
/// same collection sees the change, as in PowerShell; and Clone and ToArray make copies.
#[test]
fn a_collection_held_in_a_property_or_item_is_changed_where_it_is() {
    translates(&[
        ("$c.L.Add(1)", "dotnet-target --check $c.L; var-set c \"L\" += ([1])\n"),
        ("$x.Items[0].Add(2)", "dotnet-target --check $x.Items[0]; var-set x \"Items\" 0 += ([2])\n"),
        ("$a.L.AddRange($b)", "dotnet-target --check $a.L; var-set a \"L\" += (($b | list))\n"),
        ("$o.Q.Insert(0, 1)", "dotnet-target --check $o.Q; dotnet-string Insert $o.Q (0) (1)\n"),
        ("$l = [System.Collections.Generic.List[int]]::new()\n$l2 = $l\n$l2.Clear()", "let l = (list --of 'System.Collections.Generic.List`1[System.Int32]')\nlet l2 = $l\ndotnet-target --check $l2; var-set l2 = ([])\n"),
        ("$h.Clone()", "(clone (dotnet-target $h))\n"),
    ]);
}
