//! What each cmdlet (and alias) becomes, with each of its parameters, and what it refuses.

use super::tests::{refuses, translates};

#[test]
fn unix_style_words_go_to_the_command_of_that_name() {
    translates(&[
        ("ls -la src", "ls -la src\n"),
        ("cat -n a.txt", "cat -n a.txt\n"),
        ("rm -rf target", "rm -rf target\n"),
        ("cp -r a b", "cp -r a b\n"),
        ("mv -f a b", "mv -f a b\n"),
        ("mkdir -p a/b", "mkdir -p a/b\n"),
        ("sort -u", "sort -u\n"),
        ("sleep -s 1", "sleep -s 1\n"),
        ("touch -c a", "touch -c a\n"),
        ("ls", "ls\n"),
        ("sort", "sort\n"),
    ]);
}

#[test]
fn locations() {
    translates(&[
        ("Set-Location ./src", "cd ./src\n"),
        ("Set-Location -Path ./src", "cd ./src\n"),
        ("Set-Location -LiteralPath 'a b'", "cd \"a b\"\n"),
        ("Set-Location -PSPath x", "cd x\n"),
        ("Set-Location", "cd\n"),
        ("cd src", "cd src\n"),
        ("sl src", "cd src\n"),
        ("chdir src", "cd src\n"),
        ("Set-Location missing -ErrorAction SilentlyContinue", "cd missing 2> /dev/null\n"),
        ("Set-Location missing -ea Ignore", "cd missing 2> /dev/null\n"),
        ("Push-Location webapp", "pushd webapp\n"),
        ("Push-Location -Path webapp", "pushd webapp\n"),
        ("Push-Location -LiteralPath webapp", "pushd webapp\n"),
        ("Push-Location -StackName s webapp", "pushd webapp\n"),
        ("Push-Location", "pushd .\n"),
        ("pushd webapp", "pushd webapp\n"),
        ("Pop-Location", "popd\n"),
        ("Pop-Location -StackName s", "popd\n"),
        ("popd", "popd\n"),
        ("Get-Location", "pwd --ps\n"),
        ("pwd", "pwd --ps\n"),
        ("gl", "pwd --ps\n"),
        ("Get-Location > here.txt", "pwd --ps > here.txt\n"),
    ]);
}

#[test]
fn write_host() {
    translates(&[
        ("Write-Host", "print\n"),
        ("Write-Host 'Done'", "print \"Done\"\n"),
        ("Write-Host -Object 'Done'", "print \"Done\"\n"),
        ("Write-Host 'Done' -ForegroundColor Green", "print -c green \"Done\"\n"),
        ("Write-Host 'Done' -ForegroundColor $color", "print -c $color \"Done\"\n"),
        ("Write-Host 'Done' -BackgroundColor DarkRed", "print -b darkred \"Done\"\n"),
        ("Write-Host 'Done' -NoNewline", "print -n \"Done\"\n"),
        ("Write-Host a b $c", "print a b $c\n"),
        ("Write-Host 'x' -fore Cyan", "print -c cyan \"x\"\n"),
        ("Write-Host 'x' -NoNewline:$false", "print \"x\"\n"),
    ]);
    refuses(&[
        ("Write-Host 'x' -Separator ','", "line 1: Write-Host -Separator isn't translated"),
    ]);
}

#[test]
fn write_output() {
    translates(&[
        ("Write-Output", "echo\n"),
        ("Write-Output 1", "1\n"),
        ("Write-Output 'a' 'b'", "echo ([\"a\", \"b\"])\n"),
        ("Write-Output -InputObject $x", "$x\n"),
        ("Write-Output $x -NoEnumerate", "echo $x\n"),
        ("echo hi", "\"hi\"\n"),
        ("write 'w'", "\"w\"\n"),
        ("Write-Output 'x' > out.txt", "echo \"x\" > out.txt\n"),
    ]);
}

#[test]
fn write_warning_error_and_information() {
    translates(&[
        ("Write-Warning 'careful'", "print --warning \"careful\"\n"),
        ("Write-Warning -Message \"at $x\"", "print --warning \"at $x\"\n"),
        ("Write-Warning", "print --warning \"\"\n"),
        ("Write-Error 'failed'", "error \"failed\"\n"),
        ("Write-Error -Message 'failed' -Category InvalidData -ErrorId E1", "error \"failed\"\n"),
        ("Write-Error 'quiet' -ErrorAction SilentlyContinue", "error \"quiet\" 2> /dev/null\n"),
        ("Write-Error", "error \"\"\n"),
        ("Write-Information 'note'", ""),
        ("Write-Information -MessageData 'note' -Tags t", ""),
        ("Write-Information 'note' -InformationAction Continue", "print \"note\"\n"),
        ("Write-Information 'note' -InformationAction:Continue", "print \"note\"\n"),
        ("Write-Information 'note' -infa Continue", "print \"note\"\n"),
    ]);
}

#[test]
fn streams_that_show_nothing() {
    translates(&[
        ("Write-Verbose 'v'", ""),
        ("Write-Debug 'd'", ""),
        ("Write-Progress -Activity a", ""),
        ("Set-StrictMode -Version Latest", ""),
        ("$x | Out-Default", "$x\n"),
        ("$x | Format-Table", "$x | format-table\n"),
        ("$x | Format-Table -AutoSize -Wrap", "$x | format-table\n"),
        ("$x | ft Name, Size -HideTableHeaders", "$x | format-table --property ([\"Name\", \"Size\"]) --hide-headers\n"),
        ("$x | Format-List", "$x | format-table --list\n"),
        ("Format-List -InputObject $x -Property Name", "format-table --list --property Name $x\n"),
        ("$x | Format-Wide", "$x\n"),
        ("$x | ft", "$x | format-table\n"),
        ("$x | fl", "$x | format-table --list\n"),
    ]);
}

#[test]
fn get_content() {
    translates(&[
        ("Get-Content a.txt", "cat --lines a.txt\n"),
        ("Get-Content -Path a.txt", "cat --lines a.txt\n"),
        ("Get-Content -FullName a.txt", "cat --lines a.txt\n"),
        ("Get-Content -LiteralPath 'a [1].txt'", "cat --lines \"a [1].txt\"\n"),
        ("Get-Content -PSPath a.txt", "cat --lines a.txt\n"),
        ("Get-Content a.txt -Raw", "cat a.txt\n"),
        ("Get-Content a.txt -TotalCount 2", "cat --lines --head 2 a.txt\n"),
        ("Get-Content a.txt -Head 2", "cat --lines --head 2 a.txt\n"),
        ("Get-Content a.txt -First 2", "cat --lines --head 2 a.txt\n"),
        ("Get-Content a.txt -Tail 2", "cat --lines --tail 2 a.txt\n"),
        ("Get-Content a.txt -Last 2", "cat --lines --tail 2 a.txt\n"),
        ("Get-Content a.txt -ReadCount 1", "cat --lines a.txt\n"),
        ("$all = Get-Content a.txt -ReadCount 0", "let all = cat --lines a.txt\n"),
        ("Get-Content a.txt -ErrorAction SilentlyContinue", "cat --lines a.txt 2> /dev/null\n"),
        ("Get-Content a.txt -Encoding UTF8", "cat --lines a.txt\n"),
        ("gc a.txt", "cat --lines a.txt\n"),
        ("cat a.txt", "cat --lines a.txt\n"),
        ("type a.txt", "cat --lines a.txt\n"),
        ("Get-Content *.log", "cat --lines *.log\n"),
        ("Get-Content \"$dir/a.txt\"", "cat --lines $dir/a.txt\n"),
    ]);
    refuses(&[
        ("Get-Content a.txt -ReadCount 0 | ForEach-Object { $_ }", "line 1: Get-Content -ReadCount other than 1, or 0 when not piped on isn't translated"),
        ("Get-Content a.txt -ReadCount 5", "line 1: Get-Content -ReadCount other than 1, or 0 when not piped on isn't translated"),
        ("Get-Content a.txt -Delimiter ','", "line 1: Get-Content -Delimiter isn't translated"),
    ]);
}

#[test]
fn set_add_content_and_out_file() {
    translates(&[
        ("Set-Content a.txt 'text'", "save a.txt \"text\"\n"),
        ("Set-Content -Path a.txt -Value 'text'", "save a.txt \"text\"\n"),
        ("Set-Content -LiteralPath a.txt -Value 1", "save a.txt 1\n"),
        ("Set-Content a.txt -Value $v -NoNewline", "save -n a.txt $v\n"),
        ("Set-Content a.txt 'x' -Force", "save a.txt \"x\"\n"),
        ("Set-Content a.txt 'x' -Encoding utf8", "save a.txt \"x\"\n"),
        ("Set-Content a.txt 'x' -Append", "save -a a.txt \"x\"\n"),
        ("Set-Content -Path a.txt -InputObject 'x'", "save a.txt \"x\"\n"),
        ("Set-Content a.txt 'x' -ErrorAction SilentlyContinue", "save a.txt \"x\" 2> /dev/null\n"),
        ("$x | Set-Content a.txt", "$x | save a.txt\n"),
        ("Add-Content a.txt 'more'", "save -a a.txt \"more\"\n"),
        ("Add-Content -Path a.txt -Value 'more' -NoNewline", "save -a -n a.txt \"more\"\n"),
        ("sc a.txt 'x'", "save a.txt \"x\"\n"),
        ("ac a.txt 'x'", "save -a a.txt \"x\"\n"),
        ("$x | Out-File a.txt", "$x | save --format a.txt\n"),
        ("$x | Out-File -FilePath a.txt -Append", "$x | save --format -a a.txt\n"),
        ("$x | Out-File -Path a.txt -Width 200", "$x | save --format a.txt\n"),
        ("Out-File a.txt -InputObject $x -NoNewline", "save --format -n a.txt $x\n"),
    ]);
    refuses(&[
        ("Set-Content -Value 'x'", "line 1: set-content without a path isn't translated"),
    ]);
}

#[test]
fn join_path() {
    translates(&[
        ("Join-Path a b", "join-path --ps a b\n"),
        ("Join-Path -Path a -ChildPath b", "join-path --ps a b\n"),
        ("Join-Path a b c", "join-path --ps a b c\n"),
        ("Join-Path a b -AdditionalChildPath c", "join-path --ps a b c\n"),
        ("Join-Path $PSScriptRoot 'x.txt'", "join-path --ps $scriptdir \"x.txt\"\n"),
    ]);
    refuses(&[
        ("Join-Path a b -Resolve", "line 1: Join-Path -Resolve isn't translated"),
    ]);
}

#[test]
fn split_path() {
    translates(&[
        ("Split-Path a/b/c.txt", "dirname --ps a/b/c.txt\n"),
        ("Split-Path a/b/c.txt -Parent", "dirname --ps a/b/c.txt\n"),
        ("Split-Path a/b/c.txt -Leaf", "basename a/b/c.txt\n"),
        ("Split-Path a/b/c.txt -LeafBase", "basename --stem a/b/c.txt\n"),
        ("Split-Path a/b/c.txt -Extension", "basename --ext a/b/c.txt\n"),
        ("Split-Path -Path $p -Leaf", "basename $p\n"),
        ("Split-Path -LiteralPath $p", "dirname --ps $p\n"),
    ]);
    refuses(&[
        ("Split-Path $p -Qualifier", "line 1: Split-Path -Qualifier isn't translated"),
        ("Split-Path $p -NoQualifier", "line 1: Split-Path -NoQualifier isn't translated"),
        ("Split-Path $p -Resolve", "line 1: Split-Path -Resolve isn't translated"),
        ("Split-Path $p -IsAbsolute", "line 1: Split-Path -IsAbsolute isn't translated"),
    ]);
}

#[test]
fn test_path() {
    translates(&[
        ("Test-Path a.txt", "exists a.txt\n"),
        ("Test-Path -Path a.txt", "exists a.txt\n"),
        ("Test-Path -LiteralPath 'a [1].txt'", "exists \"a [1].txt\"\n"),
        ("Test-Path -PSPath a.txt", "exists a.txt\n"),
        ("Test-Path src -PathType Container", "exists --dir src\n"),
        ("Test-Path a.txt -PathType Leaf", "exists --file a.txt\n"),
        ("Test-Path a.txt -PathType Any", "exists a.txt\n"),
        ("Test-Path a.txt -Type Leaf", "exists --file a.txt\n"),
        ("Test-Path *.md", "exists *.md\n"),
        ("Test-Path", "exists \"\"\n"),
    ]);
    refuses(&[
        ("Test-Path a.txt -PathType $kind", "line 1: Test-Path -PathType other than Leaf, Container or Any written as it is isn't translated"),
        ("Test-Path a.txt -IsValid", "line 1: Test-Path -IsValid or -Filter isn't translated"),
        ("Test-Path src -Filter *.js", "line 1: Test-Path -IsValid or -Filter isn't translated"),
    ]);
}

#[test]
fn resolve_path() {
    translates(&[
        ("Resolve-Path a.txt", "realpath a.txt\n"),
        ("Resolve-Path -Path a.txt", "realpath a.txt\n"),
        ("Resolve-Path -LiteralPath a.txt", "realpath a.txt\n"),
        ("rvpa a.txt", "realpath a.txt\n"),
        ("Resolve-Path a.txt -ErrorAction SilentlyContinue", "realpath a.txt 2> /dev/null\n"),
        ("(Resolve-Path a.txt).Path", "(realpath a.txt)\n"),
        ("(Resolve-Path a.txt).ProviderPath", "(realpath a.txt)\n"),
    ]);
    refuses(&[
        ("Resolve-Path a.txt -Relative", "line 1: Resolve-Path -Relative isn't translated"),
    ]);
}

#[test]
fn get_child_item() {
    translates(&[
        ("Get-ChildItem", "ls\n"),
        ("Get-ChildItem src", "ls src\n"),
        ("Get-ChildItem -Path src", "ls src\n"),
        ("Get-ChildItem -LiteralPath 'a [1]'", "ls \"a [1]\"\n"),
        ("Get-ChildItem -PSPath src", "ls src\n"),
        ("Get-ChildItem src -Filter *.js", "ls --filter \"*.js\" src\n"),
        ("Get-ChildItem src *.js", "ls --filter \"*.js\" src\n"),
        ("Get-ChildItem src -Recurse", "ls -R src\n"),
        ("Get-ChildItem src -s", "ls -R src\n"),
        ("Get-ChildItem src -Recurse:$deep", "ls --recurse=$(bool $deep) src\n"),
        ("Get-ChildItem src -Depth 2", "ls --depth 2 src\n"),
        ("Get-ChildItem src -Directory", "ls --dirs src\n"),
        ("Get-ChildItem src -ad", "ls --dirs src\n"),
        ("Get-ChildItem src -d", "ls --dirs src\n"),
        ("Get-ChildItem src -Directory:$dirs", "ls --dirs=$(bool $dirs) src\n"),
        ("Get-ChildItem src -File", "ls --files src\n"),
        ("Get-ChildItem src -af", "ls --files src\n"),
        ("Get-ChildItem src -File:$false", "ls src\n"),
        ("Get-ChildItem src -Force", "ls -a src\n"),
        ("Get-ChildItem src -Force:$all", "ls --all=$(bool $all) src\n"),
        ("Get-ChildItem src -Name", "ls --name src\n"),
        ("Get-ChildItem src -Hidden", "ls --hidden src\n"),
        ("Get-ChildItem src -ah", "ls --hidden src\n"),
        ("Get-ChildItem src -h", "ls --hidden src\n"),
        ("Get-ChildItem src -Include *.js -Recurse", "ls -R src | where { ($it.name | like \"*.js\") }\n"),
        ("Get-ChildItem src -Include *.js, *.ts -Recurse", "ls -R src | where { ($it.name | like \"*.js\") || ($it.name | like \"*.ts\") }\n"),
        ("Get-ChildItem src -Include *.js", "ls src | where { 1 == 0 } | where { ($it.name | like \"*.js\") }\n"),
        ("Get-ChildItem src/* -Include *.js", "stat src/* 2> /dev/null | sort --by is_dir -r | where { ($it.name | like \"*.js\") }\n"),
        ("Get-ChildItem src -Exclude *.min.js", "ls src | where { !(($it.name | like \"*.min.js\")) }\n"),
        ("Get-ChildItem src -Exclude *.min.js, *.map", "ls src | where { !(($it.name | like \"*.min.js\") || ($it.name | like \"*.map\")) }\n"),
        ("Get-ChildItem src -Attributes Directory", "ls --dirs src\n"),
        ("Get-ChildItem src -Attributes !Directory", "ls --files src\n"),
        ("Get-ChildItem src -Attributes Hidden", "ls --hidden src\n"),
        ("Get-ChildItem src -FollowSymlink", "ls src\n"),
        ("Get-ChildItem src -ErrorAction SilentlyContinue", "ls src 2> /dev/null\n"),
        ("Get-ChildItem src -EA 0", "ls src 2> /dev/null\n"),
        ("Get-ChildItem *.md", "stat *.md 2> /dev/null | sort --by is_dir -r\n"),
        ("Get-ChildItem src/*.js -File -Name", "stat src/*.js 2> /dev/null | sort --by is_dir -r | where { !$it.is_dir } | get name\n"),
        ("Get-ChildItem src/* -Directory", "stat src/* 2> /dev/null | sort --by is_dir -r | where { $it.is_dir }\n"),
        ("Get-ChildItem src/*.js -Filter a* -Exclude *.min.js", "stat src/*.js 2> /dev/null | sort --by is_dir -r | where { ($it.name | like \"a*\") } | where { !(($it.name | like \"*.min.js\")) }\n"),
        ("Get-ChildItem src/* -File:$f", "stat src/* 2> /dev/null | sort --by is_dir -r | where { !(bool $f) || !$it.is_dir }\n"),
        ("Get-ChildItem \"$root/src\"", "ls $root/src\n"),
        ("gci src", "ls src\n"),
        ("dir src", "ls src\n"),
        ("ls src -Recurse", "ls -R src\n"),
        ("Get-ChildItem src > list.txt", "ls src > list.txt\n"),
    ]);
    refuses(&[
        ("Get-ChildItem src -Attributes ReadOnly", "line 1: Get-ChildItem -Attributes other than Directory, !Directory or Hidden isn't translated"),
    ]);
}

#[test]
fn get_item() {
    translates(&[
        ("Get-Item a.txt", "stat a.txt\n"),
        ("Get-Item -Path a.txt", "stat a.txt\n"),
        ("Get-Item -LiteralPath a.txt", "stat a.txt\n"),
        ("Get-Item a.txt -Force", "stat a.txt\n"),
        ("Get-Item a.txt -ErrorAction SilentlyContinue", "stat a.txt 2> /dev/null\n"),
        ("gi a.txt", "stat a.txt\n"),
    ]);
}

#[test]
fn remove_item() {
    translates(&[
        ("Remove-Item a.txt", "rm a.txt\n"),
        ("Remove-Item -Path a.txt", "rm a.txt\n"),
        ("Remove-Item -LiteralPath 'a [1].txt'", "rm \"a [1].txt\"\n"),
        ("Remove-Item -PSPath a.txt", "rm a.txt\n"),
        ("Remove-Item dist -Recurse", "rm -r dist\n"),
        ("Remove-Item dist -r", "rm -r dist\n"),
        ("Remove-Item dist -Recurse -Force", "rm -r --hidden dist\n"),
        ("Remove-Item dist -ErrorAction SilentlyContinue", "rm -f dist 2> /dev/null\n"),
        ("Remove-Item dist -ErrorAction Ignore", "rm -f dist 2> /dev/null\n"),
        ("Remove-Item a.txt b.txt", "rm a.txt b.txt\n"),
        ("Remove-Item *.log", "rm *.log\n"),
        ("ri a.txt", "rm a.txt\n"),
        ("Remove-Item Env:APP", "env-var --remove \"APP\"\n"),
        ("Remove-Item -Path env:\\APP", "env-var --remove \"APP\"\n"),
        ("Remove-Item -LiteralPath \"Env:$name\"", "env-var --remove \"$name\"\n"),
        ("Remove-Item Env:APP -ErrorAction SilentlyContinue", "env-var --set \"APP\" 2> /dev/null\n"),
        ("ri env:/APP -Force", "env-var --remove \"APP\"\n"),
        ("rm a.txt", "rm a.txt\n"),
        ("del a.txt", "rm a.txt\n"),
        ("erase a.txt", "rm a.txt\n"),
        ("rd dist", "rm dist\n"),
        ("rmdir dist", "rm dist\n"),
    ]);
    refuses(&[
        ("Remove-Item src -Include *.js", "line 1: Remove-Item -Include isn't translated"),
        ("Remove-Item src -Exclude *.js", "line 1: Remove-Item -Exclude isn't translated"),
        ("Remove-Item src -Filter *.js", "line 1: Remove-Item -Filter isn't translated"),
        ("Remove-Item Env:APP, a.txt", "line 1: Remove-Item of an environment variable with other paths isn't translated"),
    ]);
}

#[test]
fn copy_and_move_item() {
    translates(&[
        ("Copy-Item a.txt b.txt", "cp a.txt b.txt\n"),
        ("Copy-Item -Path a.txt -Destination b.txt", "cp a.txt b.txt\n"),
        ("Copy-Item -LiteralPath a.txt -Destination b.txt", "cp a.txt b.txt\n"),
        ("Copy-Item src dist -Recurse", "cp -r src dist\n"),
        ("Copy-Item a.txt b.txt -Force", "cp a.txt b.txt\n"),
        ("Copy-Item a.txt b.txt -Container", "cp a.txt b.txt\n"),
        ("Copy-Item a.txt", "cp a.txt .\n"),
        ("Copy-Item *.txt dist", "cp *.txt dist\n"),
        ("Copy-Item a.txt b.txt -ErrorAction SilentlyContinue", "cp a.txt b.txt 2> /dev/null\n"),
        ("cpi a.txt b.txt", "cp a.txt b.txt\n"),
        ("copy a.txt b.txt", "cp a.txt b.txt\n"),
        ("cp a.txt b.txt", "cp a.txt b.txt\n"),
        ("Move-Item a.txt b.txt", "mv -n a.txt b.txt\n"),
        ("Move-Item -Path a.txt -Destination b.txt -Force", "mv a.txt b.txt\n"),
        ("Move-Item -LiteralPath a.txt -Destination b.txt", "mv -n a.txt b.txt\n"),
        ("Move-Item src dist -Recurse", "mv -n src dist\n"),
        ("mi a.txt b.txt", "mv -n a.txt b.txt\n"),
        ("move a.txt b.txt", "mv -n a.txt b.txt\n"),
        ("mv a.txt b.txt", "mv -n a.txt b.txt\n"),
    ]);
    refuses(&[
        ("Copy-Item src dist -Filter *.js", "line 1: Copy-Item -Filter isn't translated"),
        ("Copy-Item src dist -Include *.js", "line 1: Copy-Item -Include isn't translated"),
        ("Copy-Item src dist -Exclude *.js", "line 1: Copy-Item -Exclude isn't translated"),
        ("Copy-Item a.txt b.txt -PassThru", "line 1: Copy-Item -PassThru isn't translated"),
        ("Move-Item a.txt b.txt -PassThru", "line 1: Move-Item -PassThru isn't translated"),
    ]);
}

#[test]
fn rename_item() {
    translates(&[
        ("Rename-Item a.txt b.txt", "mv -n a.txt (join-path (dirname a.txt) b.txt)\n"),
        ("Rename-Item -Path a.txt -NewName b.txt", "mv -n a.txt (join-path (dirname a.txt) b.txt)\n"),
        ("Rename-Item -LiteralPath a.txt -NewName b.txt -Force", "mv -n a.txt (join-path (dirname a.txt) b.txt)\n"),
        ("Rename-Item a.txt b.txt -PassThru", "mv -n a.txt (join-path (dirname a.txt) b.txt)\n"),
        ("Rename-Item a.txt b.txt -ErrorAction SilentlyContinue", "mv -n a.txt (join-path (dirname a.txt) b.txt) 2> /dev/null\n"),
        ("ren a.txt b.txt", "mv -n a.txt (join-path (dirname a.txt) b.txt)\n"),
        ("rni a.txt b.txt", "mv -n a.txt (join-path (dirname a.txt) b.txt)\n"),
    ]);
}

#[test]
fn new_item() {
    translates(&[
        ("New-Item a.txt", "touch --passthru a.txt\n"),
        ("New-Item -Path a.txt -ItemType File", "touch --passthru a.txt\n"),
        ("New-Item -ItemType File a.txt -Force", "touch --passthru -p a.txt\n"),
        ("New-Item -ItemType File a.txt -Value 'text'", "save -n a.txt \"text\"; stat a.txt\n"),
        ("New-Item -ItemType File a.txt -Value 'text' -Force", "save -n -p a.txt \"text\"; stat a.txt\n"),
        ("New-Item -Path src -Name a.txt -ItemType File", "touch --passthru (join-path src a.txt)\n"),
        ("New-Item -ItemType Directory dist", "mkdir --passthru dist\n"),
        ("New-Item -ItemType Directory dist -Force", "mkdir --passthru -p dist\n"),
        ("New-Item -Type Directory dist", "mkdir --passthru dist\n"),
        ("New-Item -ItemType directory -Path dist -ErrorAction SilentlyContinue", "mkdir --passthru dist 2> /dev/null\n"),
        ("New-Item -ItemType SymbolicLink -Path link -Target target", "link target link\n"),
        ("New-Item -ItemType SymbolicLink -Path link -Value target -Force", "link -f target link\n"),
        ("New-Item -ItemType HardLink -Path link -Target target", "link --hard target link\n"),
        ("New-Item", "touch --passthru .\n"),
        ("mkdir dist", "mkdir --passthru -p dist\n"),
        ("md dist", "mkdir --passthru -p dist\n"),
        ("ni a.txt", "touch --passthru a.txt\n"),
    ]);
    refuses(&[
        ("New-Item -ItemType SymbolicLink -Path link", "line 1: New-Item -ItemType SymbolicLink without -Target isn't translated"),
        ("New-Item -ItemType Junction -Path link -Target target", "line 1: New-Item -ItemType junction isn't translated"),
    ]);
}

#[test]
fn where_object() {
    translates(&[
        ("$x | Where-Object { $_.Size -gt 1 }", "$x | where { $it.Size > 1 }\n"),
        ("$x | Where-Object -FilterScript { $_.Size -gt 1 }", "$x | where { $it.Size > 1 }\n"),
        ("$x | ? { $_ }", "$x | where { $it }\n"),
        ("$x | where { $_ }", "$x | where { $it }\n"),
        ("$x | Where-Object Name -eq 'a'", "$x | where { $it.name eqi \"a\" }\n"),
        ("$x | Where-Object Name -ceq 'a'", "$x | where { $it.name == \"a\" }\n"),
        ("$x | Where-Object Size -gt 3", "$x | where { $it.Size > 3 }\n"),
        ("$x | Where-Object Name -like 'a*'", "$x | where { (like --of $it.name \"a*\") }\n"),
        ("$x | Where-Object Name -notlike 'a*'", "$x | where { (like --not --of $it.name \"a*\") }\n"),
        ("$x | Where-Object Name -match '^a'", "$x | where { $it.name =~ \"(?i)^a\" }\n"),
        ("$x | Where-Object Name -in $names", "$x | where { $it.name ini $names }\n"),
        ("$x | Where-Object Name -contains 'a'", "$x | where { \"a\" ini $it.name }\n"),
        ("$x | Where-Object Name -EQ:'a'", "$x | where { $it.name eqi \"a\" }\n"),
        ("$x | Where-Object -Property Name -Value 'a' -EQ", "$x | where { $it.name eqi \"a\" }\n"),
        ("$x | Where-Object Name", "$x | where { $it.name }\n"),
        ("$x | Where-Object -Property Name", "$x | where { $it.name }\n"),
    ]);
    refuses(&[
        ("$x | Where-Object", "line 1: Where-Object without a block or a property isn't translated"),
        ("$x | Where-Object Name -eq", "line 1: Where-Object with an operator but no value isn't translated"),
    ]);
}

#[test]
fn foreach_object() {
    translates(&[
        ("$x | ForEach-Object { $_ * 2 }", "$x | each { $it * 2 }\n"),
        ("$x | % { $_ }", "$x | each { $it }\n"),
        ("$x | foreach { $_ }", "$x | each { $it }\n"),
        ("$x | ForEach-Object -Process { $_ }", "$x | each { $it }\n"),
        ("$x | ForEach-Object -Begin { $n = 0 } -Process { $n++ } -End { $n }", "$x | each --begin { let n = 0 } --end { $n } { let n += 1 }\n"),
        ("$x | ForEach-Object -Begin { 'b' } -Process { $_ }", "$x | each --begin { \"b\" } { $it }\n"),
        ("$x | ForEach-Object { 'begin' } { $_ } { 'end' }", "$x | each --begin { \"begin\" } --end { \"end\" } { $it }\n"),
        ("$x | ForEach-Object { 'begin' } { $_ }", "$x | each --begin { \"begin\" } { $it }\n"),
        ("$x | ForEach-Object Name", "$x | get name\n"),
        ("$x | ForEach-Object -MemberName Name", "$x | get name\n"),
        ("$x | ForEach-Object -Parallel { $_ } -ThrottleLimit 4", "$x | each { $it }\n"),
        ("$x | ForEach-Object { $using:y }", "$x | each { $y }\n"),
        ("$x | ForEach-Object { $_ } -AsJob", "$x | each { $it }\n"),
        ("$x | ForEach-Object { $_ } > out.txt", "$x | each { $it } > out.txt\n"),
    ]);
    refuses(&[
        ("$x | ForEach-Object $name", "line 1: ForEach-Object with something other than a block or a property's name isn't translated"),
        ("$x | ForEach-Object", "line 1: ForEach-Object without a block isn't translated"),
    ]);
}

#[test]
fn select_object() {
    translates(&[
        ("$x | Select-Object -First 2", "$x | first 2\n"),
        ("$x | Select-Object -Last 2", "$x | last 2\n"),
        ("$x | Select-Object -Skip 2", "$x | skip 2\n"),
        ("$x | Select-Object -Unique", "$x | unique\n"),
        ("$x | Select-Object -Index 1", "$x | pick --index 1\n"),
        ("$x | Select-Object -ExpandProperty Name", "$x | get name\n"),
        ("$x | Select-Object -ExpandProperty FullName", "$x | get path\n"),
        ("$x | Select-Object -ExpandProperty $field", "$x | get $field\n"),
        ("$x | Select-Object Name", "$x | pick Name\n"),
        ("$x | Select-Object Name, Size", "$x | pick ([\"Name\", \"Size\"])\n"),
        ("$x | Select-Object -Property Name -ExcludeProperty Size", "$x | pick --exclude Size Name\n"),
        ("$x | Select-Object -ExcludeProperty Size", "$x | pick --exclude Size \"*\"\n"),
        ("$x | Select-Object -Skip 1 -First 2 -Unique", "$x | skip 1 | first 2 | unique\n"),
        ("$x | select -First 1", "$x | first 1\n"),
        ("$x | Select-Object -First 1 > out.txt", "$x | first 1 > out.txt\n"),
    ]);
}

#[test]
fn sort_object() {
    translates(&[
        ("$x | Sort-Object", "$x | sort\n"),
        ("$x | Sort-Object Name", "$x | sort --by name\n"),
        ("$x | Sort-Object -Property Length", "$x | sort --by length\n"),
        ("$x | Sort-Object { $_.Name }", "$x | sort --by {\n    $it.name\n}\n"),
        ("$x | Sort-Object -Descending", "$x | sort -r\n"),
        ("$x | Sort-Object -Unique", "$x | sort -u -i\n"),
        ("$x | Sort-Object -Unique -CaseSensitive", "$x | sort --case-sensitive -u\n"),
        ("$x | Sort-Object -Top 3", "$x | sort | first 3\n"),
        ("$x | Sort-Object -Bottom 3", "$x | sort | last 3\n"),
        ("$x | Sort-Object -Culture en-US", "$x | sort\n"),
        ("$x | Sort-Object -Stable", "$x | sort\n"),
        ("$x | sort Name", "$x | sort --by name\n"),
        ("$x | Sort-Object > out.txt", "$x | sort > out.txt\n"),
    ]);
}

#[test]
fn measure_object() {
    translates(&[
        ("$x | Measure-Object", "$x | measure\n"),
        ("$x | Measure-Object -Sum", "$x | measure --sum\n"),
        ("$x | Measure-Object -Average -Maximum -Minimum", "$x | measure --average --maximum --minimum\n"),
        ("$x | Measure-Object -AllStats", "$x | measure --sum --average --maximum --minimum\n"),
        ("$x | Measure-Object -Property Size -Sum", "$x | measure --by Size --sum\n"),
        ("$x | Measure-Object Size", "$x | measure --by Size\n"),
        ("$x | measure", "$x | measure\n"),
    ]);
    refuses(&[
        ("$x | Measure-Object -Line", "line 1: Measure-Object -Line, -Word or -Character isn't translated"),
        ("$x | Measure-Object -Word", "line 1: Measure-Object -Line, -Word or -Character isn't translated"),
        ("$x | Measure-Object -Character", "line 1: Measure-Object -Line, -Word or -Character isn't translated"),
    ]);
}

#[test]
fn get_command() {
    translates(&[
        ("Get-Command git", "which --info git\n"),
        ("Get-Command -Name git", "which --info git\n"),
        ("Get-Command git -ErrorAction SilentlyContinue", "which --info git 2> /dev/null\n"),
        ("Get-Command git -CommandType Application", "which --info --program git\n"),
        ("Get-Command Get-ChildItem", "echo (object {Name: \"Get-ChildItem\", CommandType: \"Cmdlet\"})\n"),
        ("Get-Command -Name Write-Host -All", "echo (object {Name: \"Write-Host\", CommandType: \"Cmdlet\"})\n"),
        ("Get-Command git -Module m", "which --info git\n"),
        ("gcm git", "which --info git\n"),
    ]);
    refuses(&[
        ("Get-Command", "line 1: Get-Command without a name isn't translated"),
    ]);
}

#[test]
fn start_sleep() {
    translates(&[
        ("Start-Sleep 2", "sleep 2\n"),
        ("Start-Sleep -Seconds 2", "sleep 2\n"),
        ("Start-Sleep -s 1", "sleep 1\n"),
        ("Start-Sleep -Milliseconds 500", "sleep 0.5\n"),
        ("Start-Sleep -m 250", "sleep 0.25\n"),
        ("Start-Sleep -ms 100", "sleep 0.1\n"),
        ("Start-Sleep -Milliseconds $ms", "sleep ($ms / 1000)\n"),
        ("sleep 1", "sleep 1\n"),
    ]);
    refuses(&[
        ("Start-Sleep -Duration $span", "line 1: Start-Sleep -Duration isn't translated"),
    ]);
}

#[test]
fn get_date() {
    translates(&[
        ("Get-Date", "date\n"),
        ("Get-Date '2026-03-05'", "date --parse \"2026-03-05\"\n"),
        ("Get-Date -Date $d", "date --parse $d\n"),
        ("Get-Date -Format 'yyyy-MM-dd'", "date | date --format \"yyyy-MM-dd\"\n"),
        ("Get-Date -UFormat '%Y'", "date | date --format \"%Y\"\n"),
        ("Get-Date -AsUTC", "date -u\n"),
        ("Get-Date -Year 2026 -Month 3 -Day 5", "date | date-set --year 2026 --month 3 --day 5\n"),
        ("Get-Date -Hour 1 -Minute 2 -Second 3 -Millisecond 4", "date | date-set --hour 1 --minute 2 --second 3 --ms 4\n"),
        ("Get-Date -UnixTimeSeconds 0", "date --unix (0)\n"),
        ("Get-Date -Date $d -Format o", "date --parse $d | date --format o\n"),
    ]);
}

#[test]
fn json() {
    translates(&[
        ("'{}' | ConvertFrom-Json", "\"{}\" | from-json\n"),
        ("ConvertFrom-Json -InputObject $text", "from-json $text\n"),
        ("$text | ConvertFrom-Json -AsHashtable -Depth 5 -NoEnumerate", "$text | from-json\n"),
        ("$x | ConvertTo-Json", "$x | to-json\n"),
        ("$x | ConvertTo-Json -Depth 5 -Compress", "$x | to-json --compress --depth 5\n"),
        ("ConvertTo-Json -InputObject $x -AsArray -EscapeHandling Default -EnumsAsStrings", "to-json $x\n"),
    ]);
}

#[test]
fn other_shapes_of_output() {
    translates(&[
        ("Clear-Host", "clear\n"),
        ("cls", "clear\n"),
        ("clear", "clear\n"),
        ("$x | Out-Null", "$x | ignore\n"),
        ("$x | Out-String", "$x | out-string\n"),
        ("$x | Out-String -Stream", "$x | out-string --stream\n"),
        ("Out-String -InputObject $x -NoNewline", "out-string --no-newline $x\n"),
        ("$x | Out-Host", "$x | each { print $it }\n"),
        ("$x | oh", "$x | each { print $it }\n"),
    ]);
}

#[test]
fn clipboard() {
    translates(&[
        ("Set-Clipboard 'text'", "clip \"text\"\n"),
        ("Set-Clipboard -Value $x -Append", "clip -a $x\n"),
        ("$x | Set-Clipboard", "$x | clip\n"),
        ("scb 'x'", "clip \"x\"\n"),
        ("Set-Clipboard 'x' -ErrorAction SilentlyContinue", "clip \"x\" 2> /dev/null\n"),
        ("Get-Clipboard", "clip --get\n"),
        ("Get-Clipboard -Raw", "clip --get | join \"\\n\"\n"),
        ("gcb", "clip --get\n"),
    ]);
    refuses(&[
        ("Set-Clipboard -Value $x -PassThru", "line 1: Set-Clipboard -PassThru isn't translated"),
    ]);
}

#[test]
fn firewall_rules() {
    translates(&[
        ("New-NetFirewallRule -DisplayName 'App' -Direction Inbound -Protocol TCP -LocalPort 8080 -Action Allow", "netsh advfirewall firewall add rule \"name=App\" dir=in \"action=allow\" \"protocol=TCP\" \"localport=8080\"\n"),
        ("New-NetFirewallRule -Name app -Direction Outbound -RemotePort 443 -Action Block -Profile Domain, Private -Program 'C:\\app.exe' -Description 'the app' -Enabled True", "netsh advfirewall firewall add rule \"name=app\" dir=out \"action=block\" \"remoteport=443\" \"profile=domain,private\" 'program=C:\\app.exe' \"description=the app\" enable=yes\n"),
        ("New-NetFirewallRule -DisplayName $name -LocalPort 80, 443 -Action Allow", "netsh advfirewall firewall add rule (\"name=\" + (str $name)) dir=in \"action=allow\" \"localport=80,443\"\n"),
        ("New-NetFirewallRule -DisplayName 'App' -LocalPort $port -ErrorAction SilentlyContinue", "netsh advfirewall firewall add rule \"name=App\" dir=in (\"localport=\" + (str $port)) 2> /dev/null\n"),
    ]);
}

#[test]
fn web_requests() {
    translates(&[
        ("Invoke-WebRequest https://example.com", "fetch --full https://example.com\n"),
        ("Invoke-WebRequest -Uri $url -OutFile page.html", "fetch -o page.html $url\n"),
        ("Invoke-WebRequest -Uri $url -Method Post -Headers $h -Body $b -ContentType 'application/json'", "fetch -X Post -H $h -d $b --content-type \"application/json\" --full $url\n"),
        ("Invoke-WebRequest $url -UserAgent agent -TimeoutSec 5 -UseBasicParsing -SkipHttpErrorCheck -MaximumRedirection 2", "fetch --user-agent agent --timeout 5 --skip-http-error-check --max-redirects 2 --full $url\n"),
        ("Invoke-WebRequest $url -PassThru -OutFile a.html", "fetch -o a.html $url\n"),
        ("Invoke-RestMethod $url", "fetch --rest $url\n"),
        ("irm $url -ErrorAction SilentlyContinue", "fetch --rest $url 2> /dev/null\n"),
        ("iwr $url", "fetch --full $url\n"),
        // (In PowerShell 7 curl and wget are the programs, as Windows PowerShell's aliases were removed: a curl
        // command line's URL, method and headers were dropped as Invoke-WebRequest's unknown parameters)
        ("curl $url", "curl $url\n"),
        ("wget $url", "wget $url\n"),
        ("curl --fail-with-body --request GET https://a.example/status --header \"Accept: */*\"", "curl --fail-with-body --request GET https://a.example/status --header \"Accept: */*\"\n"),
        ("Invoke-RestMethod @params", "fetch --rest --params $params\n"),
        ("Invoke-WebRequest @params", "fetch --full --params $params\n"),
    ]);
    refuses(&[
        // (An argument no parameter takes is PowerShell's error: it was dropped, and the request sent without it)
        ("Invoke-WebRequest https://a.example extra", "line 1: Invoke-WebRequest given an argument no parameter takes (extra) isn't translated"),
        ("Invoke-WebRequest -OutFile a.html", "line 1: invoke-webrequest without -Uri isn't translated"),
    ]);
}

#[test]
fn modules() {
    translates(&[
        ("Get-Module", "ps-modules --loaded\n"),
        ("Get-Module Pester", "ps-modules --loaded Pester\n"),
        ("Get-Module -Name Pester -ListAvailable", "ps-modules Pester\n"),
        ("Get-Module -All", "ps-modules --loaded\n"),
        ("gmo", "ps-modules --loaded\n"),
        ("Import-Module ./tools.psm1", "source ./tools.psm1\n"),
        ("Import-Module -Name ./tools.psm1 -Force -Global -DisableNameChecking", "source ./tools.psm1\n"),
        ("Import-Module \"$PSScriptRoot/tools.psm1\"", "source \"$scriptdir/tools.psm1\"\n"),
        ("Import-Module $path", "source $path\n"),
        ("Import-Module ./x.ps1 -PassThru -Prefix P", "source ./x.ps1\n"),
        ("ipmo ./tools.psm1", "source ./tools.psm1\n"),
        ("Export-ModuleMember -Function Get-It", ""),
        ("Install-Module Pester -Force -Scope CurrentUser", "pwsh -NoProfile -Command \"Install-Module 'Pester' -Force -Scope 'CurrentUser'\"\n"),
        ("Install-Module -Name Az -AllowClobber:$true", "pwsh -NoProfile -Command \"Install-Module -Name 'Az' -AllowClobber:\\$true\"\n"),
        ("Update-Module Pester", "pwsh -NoProfile -Command \"Update-Module 'Pester'\"\n"),
        ("Uninstall-Module Pester", "pwsh -NoProfile -Command \"Uninstall-Module 'Pester'\"\n"),
        ("Install-PSResource Pester", "pwsh -NoProfile -Command \"Install-PSResource 'Pester'\"\n"),
        ("Update-PSResource Pester", "pwsh -NoProfile -Command \"Update-PSResource 'Pester'\"\n"),
        ("Uninstall-PSResource Pester", "pwsh -NoProfile -Command \"Uninstall-PSResource 'Pester'\"\n"),
        ("Install-Module $name -RequiredVersion $v", "pwsh -NoProfile -Command \"Install-Module '$(str $name | replace \"'\" \"''\" | replace \"‘\" \"‘‘\" | replace \"’\" \"’’\" | replace \"‚\" \"‚‚\" | replace \"‛\" \"‛‛\")' -RequiredVersion '$(str $v | replace \"'\" \"''\" | replace \"‘\" \"‘‘\" | replace \"’\" \"’’\" | replace \"‚\" \"‚‚\" | replace \"‛\" \"‛‛\")'\"\n"),
        ("Install-Module \"it's\"", "pwsh -NoProfile -Command \"Install-Module 'it''s'\"\n"),
    ]);
    refuses(&[
        ("Import-Module Az", "line 1: Import-Module Az, a module of PowerShell's own isn't translated"),
        ("Import-Module", "line 1: Import-Module without a module isn't translated"),
    ]);
}

#[test]
fn select_string() {
    translates(&[
        ("Select-String -Path a.txt -Pattern 'x'", "match-lines --show \"x\" --path a.txt\n"),
        ("Select-String 'x' a.txt", "match-lines --show \"x\" --path a.txt\n"),
        ("Select-String -Pattern 'x' -Path *.log", "match-lines --show \"x\" --path *.log\n"),
        ("Select-String -Pattern 'x' -LiteralPath a.txt", "match-lines --show \"x\" --path a.txt\n"),
        ("$lines | Select-String 'x'", "$lines | match-lines --show \"x\"\n"),
        ("Select-String -InputObject $t -Pattern 'x'", "match-lines --show \"x\" $t\n"),
        ("Select-String 'x' a.txt -SimpleMatch", "match-lines -s --show \"x\" --path a.txt\n"),
        ("Select-String 'x' a.txt -CaseSensitive", "match-lines -c --show \"x\" --path a.txt\n"),
        ("Select-String 'x' a.txt -AllMatches", "match-lines -a --show \"x\" --path a.txt\n"),
        ("Select-String 'x' a.txt -NotMatch", "match-lines -v --show \"x\" --path a.txt\n"),
        ("Select-String 'x' a.txt -Quiet", "match-lines -q \"x\" --path a.txt\n"),
        ("Select-String 'x' a.txt -List", "match-lines --first --show \"x\" --path a.txt\n"),
        ("Select-String 'x' a.txt -Raw", "match-lines \"x\" --path a.txt | get line\n"),
        ("$m = Select-String 'x' a.txt", "let m = match-lines \"x\" --path a.txt\n"),
        ("Select-String 'x' a.txt | ForEach-Object { $_.Line }", "match-lines \"x\" --path a.txt | each { $it.Line }\n"),
        ("Select-String 'x' a.txt -ErrorAction SilentlyContinue", "match-lines --show \"x\" --path a.txt 2> /dev/null\n"),
        ("sls 'x' a.txt", "match-lines --show \"x\" --path a.txt\n"),
    ]);
    refuses(&[
        ("Select-String 'x' a.txt -Context 1 -Include *.txt -Exclude b* -NoEmphasis", "line 1: Select-String -Context isn't translated; line 1: Select-String -Include isn't translated; line 1: Select-String -Exclude isn't translated"),
        ("Select-String -Path a.txt", "line 1: Select-String without a pattern isn't translated"),
    ]);
}

#[test]
fn processes() {
    translates(&[
        ("Get-Process", "ps\n"),
        ("Get-Process pwsh", "ps --name pwsh\n"),
        ("Get-Process -Name pwsh", "ps --name pwsh\n"),
        ("Get-Process -ProcessName pwsh -IncludeUserName", "ps --name pwsh\n"),
        ("Get-Process -Id $pid", "ps --id $pid\n"),
        ("Get-Process -InputObject $p", "echo $p\n"),
        ("Get-Process pwsh -ErrorAction SilentlyContinue", "ps --name pwsh 2> /dev/null\n"),
        ("gps", "ps\n"),
        ("Stop-Process -Id 42", "kill 42\n"),
        ("Stop-Process 42 -Force", "kill 42\n"),
        ("Stop-Process -Name notepad", "ps --name notepad | kill\n"),
        ("Stop-Process -ProcessName notepad -ErrorAction SilentlyContinue", "ps --name notepad 2> /dev/null | kill 2> /dev/null\n"),
        ("Stop-Process -InputObject $p -PassThru", "kill $p\n"),
        ("$p | Stop-Process", "$p | kill\n"),
        ("spps 42", "kill 42\n"),
        ("Wait-Process -Id 42", "wait-pid 42\n"),
        ("Wait-Process notepad", "ps --name notepad | wait-pid\n"),
        ("Wait-Process -Name notepad -Timeout 5", "ps --name notepad | wait-pid --timeout 5\n"),
        ("Wait-Process -InputObject $p", "wait-pid $p\n"),
        ("Wait-Process -Id 42 -ErrorAction SilentlyContinue", "wait-pid 42 2> /dev/null\n"),
    ]);
}

#[test]
fn ports() {
    translates(&[
        ("Get-NetTCPConnection -LocalPort 8080 -State Listen", "ports --port 8080\n"),
        ("Get-NetTCPConnection -State Listen", "ports\n"),
        ("Get-NetTCPConnection -State Listen -OwningProcess $pid", "ports | where { $it.OwningProcess == $pid }\n"),
        ("Get-NetTCPConnection -LocalAddress 127.0.0.1 -LocalPort 80 -State Listen", "ports --port 80 | where { $it.LocalAddress == \"127.0.0.1\" }\n"),
        ("Get-NetTCPConnection -LocalPort 80 -State Listen -ErrorAction SilentlyContinue", "ports --port 80 2> /dev/null\n"),
    ]);
    refuses(&[
        ("Get-NetTCPConnection -LocalPort 80", "line 1: Get-NetTCPConnection for connections other than those listening (-State Listen) isn't translated"),
        ("Get-NetTCPConnection -State Established", "line 1: Get-NetTCPConnection -State Established isn't translated"),
        ("Get-NetTCPConnection -State Listen -RemotePort 80", "line 1: Get-NetTCPConnection for connections other than those listening (-State Listen) isn't translated"),
        ("Get-NetTCPConnection -State Listen -RemoteAddress 1.2.3.4", "line 1: Get-NetTCPConnection for connections other than those listening (-State Listen) isn't translated"),
    ]);
}

#[test]
fn start_process() {
    translates(&[
        ("Start-Process notepad", "start --window notepad\n"),
        ("Start-Process -FilePath notepad -ArgumentList 'a.txt'", "start --window --arg-line \"a.txt\" notepad\n"),
        ("Start-Process notepad 'a.txt'", "start --window --arg-line \"a.txt\" notepad\n"),
        ("Start-Process cargo -ArgumentList 'build', '--release' -Wait -NoNewWindow", "start --wait --arg-line ([\"build\", \"--release\"]) cargo\n"),
        ("Start-Process cargo -Args 'x' -PassThru", "start --passthru --window --arg-line \"x\" cargo\n"),
        ("Start-Process cargo -WindowStyle Hidden", "start cargo\n"),
        ("Start-Process cargo -WindowStyle Minimized", "start --window cargo\n"),
        ("Start-Process pwsh -Verb RunAs", "start --window --verb \"RunAs\" pwsh\n"),
        ("Start-Process cargo -WorkingDirectory src -RedirectStandardOutput out.txt -RedirectStandardError err.txt -RedirectStandardInput in.txt", "start --window --dir ((str \"src\") | replace -r '`([`*?\\[\\]])' '$1') --out out.txt --err err.txt --in in.txt cargo\n"),
        ("Start-Process cargo -UseNewEnvironment -LoadUserProfile", "start --window cargo\n"),
        ("Start-Process cargo -ErrorAction SilentlyContinue", "start --window cargo 2> /dev/null\n"),
        ("saps notepad", "start --window notepad\n"),
        ("start notepad", "start --window notepad\n"),
    ]);
    refuses(&[
        ("Start-Process", "line 1: Start-Process without a program isn't translated"),
    ]);
}

#[test]
fn transcripts() {
    translates(&[
        ("Start-Transcript log.txt", "transcript start log.txt\n"),
        ("Start-Transcript -Path log.txt -Append", "transcript start -a log.txt\n"),
        ("Start-Transcript -LiteralPath log.txt -UseMinimalHeader -IncludeInvocationHeader -Force -NoClobber", "transcript start log.txt\n"),
        ("Start-Transcript -OutputDirectory logs", "transcript start (join-path logs (\"PowerShell_transcript.\" + (host-name) + \".\" + (date --format yyyyMMddHHmmss) + \".txt\"))\n"),
        ("Start-Transcript", "transcript start (join-path (special-folder MyDocuments) (\"PowerShell_transcript.\" + (host-name) + \".\" + (date --format yyyyMMddHHmmss) + \".txt\"))\n"),
        ("Start-Transcript log.txt -ErrorAction SilentlyContinue", "transcript start log.txt 2> /dev/null\n"),
        ("Stop-Transcript", "transcript stop\n"),
        ("Stop-Transcript -ErrorAction SilentlyContinue", "transcript stop 2> /dev/null\n"),
    ]);
}

#[test]
fn read_host() {
    translates(&[
        ("Read-Host", "read-line\n"),
        ("Read-Host 'Name'", "read-line \"Name\"\n"),
        ("Read-Host -Prompt 'Name'", "read-line \"Name\"\n"),
        ("Read-Host 'Password' -AsSecureString", "read-line --secret \"Password\"\n"),
        ("Read-Host 'Password' -MaskInput", "read-line --secret \"Password\"\n"),
    ]);
}

#[test]
fn get_random() {
    translates(&[
        ("Get-Random", "random\n"),
        ("Get-Random 10", "random --max 10\n"),
        ("Get-Random -Maximum 10 -Minimum 1", "random --min 1 --max 10\n"),
        ("Get-Random -InputObject $list", "random $list\n"),
        ("Get-Random -InputObject $list -Count 2", "random --count 2 $list\n"),
        ("$list | Get-Random", "$list | random\n"),
        ("Get-Random -SetSeed 1", "random\n"),
        ("$list | Get-Random -Shuffle", "$list | random --count 2147483647\n"),
    ]);
}

#[test]
fn new_object() {
    translates(&[
        ("New-Object PSObject -Property @{ A = 1 }", "object ({A: 1})\n"),
        ("New-Object -TypeName PSCustomObject -Property $props", "object $props\n"),
        ("New-Object psobject", "from-json \"{}\"\n"),
        ("New-Object System.Object", "from-json \"{}\"\n"),
        ("New-Object hashtable", "from-json \"{}\"\n"),
        ("New-Object hashtable -Property @{ a = 1 }", "echo ({a: 1})\n"),
        ("New-Object System.Collections.Generic.List[string]", "list --of 'System.Collections.Generic.List`1[System.String]'\n"),
        ("New-Object System.Collections.ArrayList", "list --of \"System.Collections.ArrayList\"\n"),
        ("New-Object System.Collections.Queue", "list --of \"System.Collections.Queue\"\n"),
        ("New-Object System.Collections.Stack", "list --of \"System.Collections.Stack\"\n"),
        ("New-Object 'System.Collections.Generic.HashSet[string]'", "list --of 'System.Collections.Generic.HashSet`1[System.String]'\n"),
        ("New-Object System.Text.StringBuilder", "echo \"\"\n"),
        ("New-Object System.Security.Cryptography.HMACSHA256", "echo ({Key: []})\n"),
        ("New-Object System.Text.UTF8Encoding($false)", "echo \"utf8\"\n"),
        ("New-Object System.Text.ASCIIEncoding", "echo \"ascii\"\n"),
        ("New-Object System.Text.UnicodeEncoding", "echo \"unicode\"\n"),
        ("New-Object regex 'a+'", "echo (str \"a+\")\n"),
        ("New-Object -TypeName regex -ArgumentList 'a+'", "echo (str \"a+\")\n"),
        ("New-Object -ComObject WScript.Shell", "echo ({ComObject: \"WScript.Shell\"})\n"),
        ("New-Object psobject -Strict", "from-json \"{}\"\n"),
    ]);
    refuses(&[
        ("New-Object System.Collections.Generic.Dictionary[string,int]", "line 1: New-Object of a type not written as it is isn't translated"),
        ("New-Object regex", "line 1: New-Object regex without a pattern isn't translated"),
        ("New-Object -ComObject Excel.Application", "line 1: New-Object -ComObject other than WScript.Shell isn't translated"),
        ("New-Object System.Net.WebClient", "line 1: New-Object System.Net.WebClient isn't translated"),
        ("New-Object -TypeName $type", "line 1: New-Object of a type not written as it is isn't translated"),
    ]);
}

#[test]
fn new_timespan() {
    translates(&[
        ("New-TimeSpan -Hours 1", "span --hours 1\n"),
        ("New-TimeSpan -Days 1 -Hours 2 -Minutes 3 -Seconds 4 -Milliseconds 5", "span --days 1 --hours 2 --minutes 3 --seconds 4 --ms 5\n"),
        ("New-TimeSpan -Start $a -End $b", "echo ((date --parse $b) - (date --parse $a))\n"),
        ("New-TimeSpan -Start '2026-01-01'", "echo ((date) - (date --parse \"2026-01-01\"))\n"),
        ("New-TimeSpan -End $b", "echo ((date --parse $b) - (date))\n"),
        ("New-TimeSpan $a $b", "echo ((date --parse $b) - (date --parse $a))\n"),
    ]);
}

#[test]
fn file_hashes() {
    translates(&[
        ("Get-FileHash a.txt", "hash --file a.txt\n"),
        ("Get-FileHash -Path a.txt -Algorithm MD5", "hash --file -a MD5 a.txt\n"),
        ("Get-FileHash -LiteralPath a.txt -Algorithm SHA1", "hash --file -a SHA1 a.txt\n"),
        ("Get-FileHash a.txt -ErrorAction SilentlyContinue", "hash --file a.txt 2> /dev/null\n"),
    ]);
    refuses(&[
        ("Get-FileHash -InputStream $s", "line 1: Get-FileHash -InputStream isn't translated"),
    ]);
}

#[test]
fn group_object() {
    translates(&[
        ("$x | Group-Object Kind", "$x | group --by \"Kind\"\n"),
        ("$x | Group-Object -Property Kind", "$x | group --by \"Kind\"\n"),
        ("$x | Group-Object { $_.Name[0] }", "$x | group --by {\n    $it.name[0]\n}\n"),
        ("$x | Group-Object Kind -NoElement", "$x | group --by \"Kind\" --no-element\n"),
        ("$x | Group-Object Kind -CaseSensitive", "$x | group --by \"Kind\" --case-sensitive\n"),
        ("$x | Group-Object Kind -AsHashTable", "$x | group --by \"Kind\" | each { map-of $it.Name $it.Group } | each --begin { let ps_groups = {} } --end { $ps_groups } { let ps_groups = $ps_groups + $it }\n"),
        ("$x | Group-Object Kind -AsHashTable -AsString", "$x | group --by \"Kind\" | each { map-of $it.Name $it.Group } | each --begin { let ps_groups = {} } --end { $ps_groups } { let ps_groups = $ps_groups + $it }\n"),
        ("$x | group Kind", "$x | group --by \"Kind\"\n"),
        ("$x | Group-Object", "$x | group\n"),
        ("$x | Group-Object Kind > out.txt", "$x | group --by \"Kind\" > out.txt\n"),
    ]);
}

#[test]
fn get_member() {
    translates(&[
        ("$x | Get-Member", "$x | members\n"),
        ("$x | Get-Member -Name N*", "$x | members | where { ($it.Name | like \"N*\") }\n"),
        ("$x | Get-Member -MemberType Property", "$x | members\n"),
        ("$x | Get-Member -MemberType NoteProperty -Force -Static", "$x | members\n"),
        ("$x | gm", "$x | members\n"),
        ("$x | Get-Member > out.txt", "$x | members > out.txt\n"),
    ]);
    refuses(&[
        ("$x | Get-Member -Type Method", "line 1: Get-Member -MemberType Method isn't translated"),
    ]);
}

#[test]
fn csv() {
    translates(&[
        ("Import-Csv a.csv", "from-csv --path a.csv\n"),
        ("Import-Csv -Path a.csv -Delimiter ';'", "from-csv -d \";\" --path a.csv\n"),
        ("Import-Csv -LiteralPath a.csv -Header 'a', 'b'", "from-csv --header ([\"a\", \"b\"]) --path a.csv\n"),
        ("Import-Csv a.csv -Encoding UTF8 -UseCulture", "from-csv --path a.csv\n"),
        ("Import-Csv a.csv -ErrorAction SilentlyContinue", "from-csv --path a.csv 2> /dev/null\n"),
        ("ipcsv a.csv", "from-csv --path a.csv\n"),
        ("$text | ConvertFrom-Csv", "$text | from-csv\n"),
        ("ConvertFrom-Csv -InputObject $text -Delimiter ';' -Header 'a'", "from-csv -d \";\" --header \"a\" $text\n"),
        ("ConvertFrom-Csv $text", "from-csv $text\n"),
        ("Import-Csv -Delimiter \";\"", "from-csv -d \";\"\n"),
        ("$rows | Export-Csv a.csv", "$rows | to-csv --path a.csv\n"),
        ("$rows | Export-Csv -Path a.csv -NoTypeInformation -Delimiter ';'", "$rows | to-csv -d \";\" --path a.csv\n"),
        ("$rows | Export-Csv a.csv -NTI -Append -Force -Encoding UTF8 -UseCulture -UseQuotes Always", "$rows | to-csv -a --path a.csv\n"),
        ("$rows | Export-Csv a.csv -NoHeader", "$rows | to-csv --no-header --path a.csv\n"),
        ("Export-Csv -InputObject $rows -Path a.csv", "echo $rows | to-csv --path a.csv\n"),
        ("$rows | Export-Csv a.csv -ErrorAction SilentlyContinue", "$rows | to-csv --path a.csv 2> /dev/null\n"),
        ("$rows | epcsv a.csv", "$rows | to-csv --path a.csv\n"),
        ("$rows | ConvertTo-Csv", "$rows | to-csv\n"),
        ("$rows | ConvertTo-Csv -NoTypeInformation -Delimiter ';'", "$rows | to-csv -d \";\"\n"),
        ("ConvertTo-Csv -InputObject $rows", "echo $rows | to-csv\n"),
    ]);
}

#[test]
fn remove_variable() {
    translates(&[
        ("Remove-Variable a", "let a = null\n"),
        ("Remove-Variable -Name a, b -Scope Script -Force", "let a = null; let b = null\n"),
        ("Remove-Variable -Name it", "let ps_it = null\n"),
        ("rv a", "let a = null\n"),
    ]);
    refuses(&[
        ("Remove-Variable -Name $name", "line 1: Remove-Variable of a name from a value isn't translated"),
    ]);
}

#[test]
fn invoke_command() {
    translates(&[
        ("Invoke-Command { 'x' }", "run {\n    \"x\"\n}\n"),
        ("Invoke-Command -ScriptBlock { param($a) $a } -ArgumentList 1", "run (fn ps_block1(a) {\n    $a\n}; \"ps_block1\") (1)\n"),
        ("Invoke-Command -ScriptBlock $sb -ArgumentList 1, 'two'", "run $sb (1) \"two\"\n"),
        ("Invoke-Command { 'x' } -NoNewScope", "run {\n    \"x\"\n}\n"),
        ("icm { 'x' }", "run {\n    \"x\"\n}\n"),
    ]);
    refuses(&[
        ("Invoke-Command -ComputerName server { 'x' }", "line 1: Invoke-Command's -ComputerName isn't translated"),
        ("Invoke-Command -ComputerName server", "line 1: Invoke-Command's -ComputerName isn't translated"),
    ]);
}

#[test]
fn registry() {
    translates(&[
        ("Get-ItemPropertyValue -Path 'HKCU:\\Software\\App' -Name Version", "registry get 'HKCU:\\Software\\App' Version\n"),
        ("gpv 'HKCU:\\Software\\App' Version", "registry get 'HKCU:\\Software\\App' Version\n"),
        ("Get-ItemProperty 'HKCU:\\Software\\App'", "registry get --all 'HKCU:\\Software\\App'\n"),
        ("Get-ItemProperty -Path 'HKCU:\\Software\\App' -Name Version", "registry get --all 'HKCU:\\Software\\App' Version\n"),
        ("gp 'HKCU:\\Software\\App'", "registry get --all 'HKCU:\\Software\\App'\n"),
        ("Set-ItemProperty -Path 'HKCU:\\Software\\App' -Name Version -Value 2", "registry set 'HKCU:\\Software\\App' Version 2\n"),
        ("Set-ItemProperty 'HKCU:\\Software\\App' Version 2 -Type DWord", "registry set --type DWord 'HKCU:\\Software\\App' Version 2\n"),
        ("sp 'HKCU:\\Software\\App' Version 2", "registry set 'HKCU:\\Software\\App' Version 2\n"),
        ("New-ItemProperty -Path 'HKCU:\\Software\\App' -Name Version -Value 2 -PropertyType String -Force", "registry set --type String 'HKCU:\\Software\\App' Version 2\n"),
        ("Remove-ItemProperty -Path 'HKCU:\\Software\\App' -Name Version", "registry remove 'HKCU:\\Software\\App' Version\n"),
        ("rp 'HKCU:\\Software\\App' Version", "registry remove 'HKCU:\\Software\\App' Version\n"),
        ("Get-ItemProperty -LiteralPath 'HKCU:\\Software\\App' -ErrorAction SilentlyContinue", "registry get --all 'HKCU:\\Software\\App' 2> /dev/null\n"),
    ]);
    refuses(&[
        ("Get-ItemProperty -Name Version", "line 1: get-itemproperty without a path isn't translated"),
    ]);
}

#[test]
fn windows_events() {
    translates(&[
        ("Get-WinEvent -LogName Application", "win-events --log Application\n"),
        ("Get-WinEvent -LogName Application -MaxEvents 10 -Oldest", "win-events --max 10 --log Application\n"),
        ("Get-WinEvent -FilterHashtable @{ LogName = 'Application'; Level = 2 }", "win-events --filter ({LogName: \"Application\", Level: 2})\n"),
        ("Get-WinEvent Application -ErrorAction SilentlyContinue", "win-events --log Application 2> /dev/null\n"),
    ]);
}

#[test]
fn cim_instances() {
    translates(&[
        ("Get-CimInstance Win32_Process", "ps\n"),
        ("Get-CimInstance -ClassName Win32_Process -Filter \"Name = 'node.exe'\"", "ps --name \"node\" 2> /dev/null\n"),
        ("Get-CimInstance -Class Win32_Process -Filter 'Name=\"pwsh\"' -Namespace root -Property Name", "ps --name \"pwsh\" 2> /dev/null\n"),
        ("gcim Win32_Process", "ps\n"),
        ("Get-WmiObject Win32_Process", "ps\n"),
        ("gwmi Win32_Process", "ps\n"),
    ]);
    refuses(&[
        ("Get-CimInstance Win32_Service", "line 1: Get-CimInstance Win32_Service isn't translated"),
        ("Get-CimInstance Win32_Process -Filter \"ProcessId = 4\"", "line 1: Get-CimInstance -Filter ProcessId = 4 isn't translated"),
    ]);
}

#[test]
fn set_item() {
    translates(&[
        ("Set-Item env:APP 'value'", "env-var --set \"APP\" \"value\"\n"),
        ("Set-Item -Path Env:APP -Value $v -Force", "env-var --set \"APP\" $v\n"),
        ("Set-Item -LiteralPath \"env:$name\" -Value 1", "env-var --set \"$name\" 1\n"),
        ("Set-Item env:APP", "env-var --set \"APP\" \"\"\n"),
        ("si env:APP 'x'", "env-var --set \"APP\" \"x\"\n"),
    ]);
    refuses(&[
        ("Set-Item HKCU:\\x 'y'", "line 1: Set-Item on something other than an environment variable isn't translated"),
        ("Set-Item $path 'y'", "line 1: Set-Item on something other than an environment variable isn't translated"),
    ]);
}

#[test]
fn get_culture() {
    translates(&[
        ("Get-Culture", "echo {Name: \"en-US\", TextInfo: {ToString: \"TextInfo - en-US\"}}\n"),
        ("(Get-Culture).Name", "(echo {Name: \"en-US\", TextInfo: {ToString: \"TextInfo - en-US\"}}).name\n"),
    ]);
}

#[test]
fn add_member() {
    translates(&[
        ("$o | Add-Member -NotePropertyName B -NotePropertyValue 2", "let o.B = 2\n"),
        ("$o | Add-Member -MemberType NoteProperty -Name C -Value 3", "let o.C = 3\n"),
        ("$o | Add-Member -NotePropertyMembers @{ D = 4 }", "let o = $o + ({D: 4})\n"),
        ("$o | Add-Member NoteProperty E 5 -Force -PassThru", "let o.E = 5; $o\n"),
        ("$o | Add-Member -NotePropertyName 'two words' -NotePropertyValue 2", "let o[\"two words\"] = 2\n"),
        ("$o | Add-Member -NotePropertyName $n -NotePropertyValue 2", "let o[$n] = 2\n"),
        ("$o | Add-Member -NotePropertyName B", "let o.B = null\n"),
        ("$o.Inner | Add-Member -NotePropertyName B -NotePropertyValue 2", "let o.Inner.B = 2\n"),
    ]);
    refuses(&[
        ("$o | Add-Member -MemberType ScriptMethod -Name M -Value { 1 }", "line 1: Add-Member -MemberType ScriptMethod isn't translated"),
        ("$o | Add-Member -MemberType ScriptProperty -Name M -Value { 1 } -SecondValue { 2 }", "line 1: Add-Member -MemberType ScriptProperty isn't translated"),
        ("Add-Member -NotePropertyName B -NotePropertyValue 2", "line 1: the cmdlet Add-Member isn't translated"),
    ]);
}

#[test]
fn other_parameters_of_cmdlets() {
    translates(&[
        ("New-NetFirewallRule -DisplayName 'App' -Enabled False", "netsh advfirewall firewall add rule \"name=App\" dir=in enable=no\n"),
        ("New-NetFirewallRule -DisplayName 'App' -Enabled:$false", "netsh advfirewall firewall add rule \"name=App\" dir=in enable=no\n"),
        ("New-Object System.Collections.Specialized.OrderedDictionary", "from-json \"{}\"\n"),
        ("Install-Module -Name:$name", "pwsh -NoProfile -Command \"Install-Module -Name:'$(str $name | replace \"'\" \"''\" | replace \"‘\" \"‘‘\" | replace \"’\" \"’’\" | replace \"‚\" \"‚‚\" | replace \"‛\" \"‛‛\")'\"\n"),
        ("[array]::Reverse($a.Items[0])", "var-set a \"Items\" 0 = ($a.Items[0] | reverse | list)\n"),
        ("Get-Content -Path:a.txt", "cat --lines a.txt\n"),
        ("Get-Item a.txt -ErrorAction", "stat a.txt\n"),
        ("Get-ChildItem -Recurse:1", "ls -R\n"),
        ("Get-ChildItem -Recurse:0", "ls\n"),
        ("Write-Host 'x' -NoNewline:1", "print -n \"x\"\n"),
        ("Get-ChildItem src *.js extra", "ls --filter \"*.js\" src extra\n"),
        ("Get-ChildItem src/* -Include *.js, *.ts", "stat src/* 2> /dev/null | sort --by is_dir -r | where { ($it.name | like \"*.js\") || ($it.name | like \"*.ts\") }\n"),
        ("$x | Where-Object Name -Value", "$x | where { $it.name }\n"),
        ("Get-ChildItem \"$dir/a b\"", "ls \"$dir/a b\"\n"),
        ("Get-ChildItem \"a$true$false$null\"", "ls aTrueFalse\n"),
        ("Get-ChildItem \"a$PWD\"", "ls \"a$((pwd --ps))\"\n"),
        ("Get-ChildItem \"$(Get-Location)/a\"", "ls \"$(pwd --ps)/a\"\n"),
        ("Test-Path \"a$true\"", "exists aTrue\n"),
        ("tool a\"b c\"d", "tool \"ab cd\"\n"),
        ("Write-Output a$x", "\"a$x\"\n"),
        ("Write-Output \"a`rb\"", "\"a\\rb\"\n"),
        ("Write-Output 2.5", "2.5\n"),
        ("Get-ChildItem -Filter 1.5", "ls --filter 1.5\n"),
    ]);
    refuses(&[
        ("New-NetFirewallRule -DisplayName 'App' -Enabled $on", "line 1: New-NetFirewallRule -Enabled other than True or False isn't translated"),
        ("Remove-Variable", "line 1: Remove-Variable of a name from a value isn't translated"),
        ("Invoke-Command -ArgumentList 1", "line 1: Invoke-Command without a script block (on other computers) isn't translated"),
        ("[array]::Sort(@(3, 1))", "line 1: [array]::Sort() isn't translated"),
        ("Write-Host 'x' -NoNewline:$v", "line 1: Write-Host -NoNewline: set by a value isn't translated"),
        ("Copy-Item -Destination x", "line 1: Copy-Item without a path isn't translated"),
        ("$x | Where-Object -Property", "line 1: Where-Object without a block or a property isn't translated"),
        ("$x | Where-Object -FilterScript $sb", "line 1: Where-Object without a block or a property isn't translated"),
        ("$x | Where-Object Name -Foo 'a'", "line 1: the -foo operator isn't translated"),
    ]);
}

/// Join-String given its items or its property's name in a variable isn't translated wrongly: it's said.
#[test]
fn join_string_refuses_what_it_cant_translate() {
    refuses(&[
        ("Join-String -InputObject $x", "line 1: Join-String -InputObject isn't translated"),
        ("$x | Join-String -Property $name", "line 1: Join-String -Property given as a variable isn't translated"),
    ]);
}

/// PowerShell's own cmdlets Proxy Terminal hasn't are refused however their names are written: in small letters one
/// was run as a program of that name (2026-12-10); a program named like a cmdlet stays a program.
#[test]
fn an_untranslated_cmdlet_is_refused_in_any_case() {
    refuses(&[
        ("Update-Help", "line 1: the cmdlet Update-Help isn't translated"),
        ("update-help", "line 1: the cmdlet update-help isn't translated"),
        ("UPDATE-HELP -Force", "line 1: the cmdlet UPDATE-HELP isn't translated"),
    ]);
    assert_eq!(super::tests::t("update-desktop-database ~/.local/share/applications"), "update-desktop-database ~/.local/share/applications\n");
}

// The portable cmdlets, and Windows' with an equivalent here

#[test]
fn portable_guids_and_temporary_items() {
    translates(&[
        ("New-Guid", "guid --v7 | each { object {Guid: $it, ToString: $it} }\n"),
        ("New-Guid -Empty", "echo \"00000000-0000-0000-0000-000000000000\" | each { object {Guid: $it, ToString: $it} }\n"),
        ("$g = New-Guid", "let g = guid --v7 | each { object {Guid: $it, ToString: $it} }\n"),
        ("New-TemporaryFile", "stat (tempfile)\n"),
        ("New-TemporaryDirectory", "stat (tempdir --new)\n"),
    ]);
    refuses(&[
        ("New-Guid -InputObject 'x'", "line 1: New-Guid -InputObject isn't translated"),
    ]);
}

#[test]
fn portable_execution_policy_and_unblocking() {
    translates(&[
        ("Get-ExecutionPolicy", "echo \"Unrestricted\"\n"),
        ("Get-ExecutionPolicy -Scope CurrentUser", "echo \"Unrestricted\"\n"),
        ("Get-ExecutionPolicy -List", "echo ([(object {Scope: \"MachinePolicy\", ExecutionPolicy: \"Unrestricted\", PSView: [-13, -15]}), (object {Scope: \"UserPolicy\", ExecutionPolicy: \"Unrestricted\", PSView: [-13, -15]}), (object {Scope: \"Process\", ExecutionPolicy: \"Unrestricted\", PSView: [-13, -15]}), (object {Scope: \"CurrentUser\", ExecutionPolicy: \"Unrestricted\", PSView: [-13, -15]}), (object {Scope: \"LocalMachine\", ExecutionPolicy: \"Unrestricted\", PSView: [-13, -15]})])\n"),
        ("Set-ExecutionPolicy Bypass -Scope Process", "if $os != \"windows\" { error \"Operation is not supported on this platform.\" }\n"),
        ("Set-ExecutionPolicy -ExecutionPolicy RemoteSigned -Scope Process -Force -ErrorAction SilentlyContinue", "if $os != \"windows\" { error \"Operation is not supported on this platform.\" 2> /dev/null }\n"),
        ("Unblock-File a.zip", "unblock a.zip\n"),
        ("Unblock-File -Path *.zip", "unblock *.zip\n"),
        ("Unblock-File -LiteralPath 'a b.zip'", "unblock \"a b.zip\"\n"),
        ("Unblock-File -Path a.zip, b.zip", "unblock a.zip b.zip\n"),
    ]);
    refuses(&[
        ("Set-ExecutionPolicy Bypass", "line 1: Set-ExecutionPolicy for a scope other than Process isn't translated"),
        ("Set-ExecutionPolicy RemoteSigned -Scope CurrentUser", "line 1: Set-ExecutionPolicy for a scope other than Process isn't translated"),
        ("Unblock-File", "line 1: Unblock-File without a path isn't translated"),
    ]);
}

#[test]
fn portable_culture_and_host() {
    translates(&[
        ("Get-UICulture", "object {LCID: 1033, Name: \"en-US\", DisplayName: \"English (United States)\", ToString: \"en-US\", PSView: [16, 16]}\n"),
        ("Get-Host", "ps-host\n"),
    ]);
}

#[test]
fn portable_measure_command() {
    translates(&[
        ("Measure-Command { npm test }", "run { let ps_start1 = (date); run {\n    npm test\n} | ignore; (date) - $ps_start1 }\n"),
        ("$t = Measure-Command -Expression { $x = 1 }", "let t = run { let ps_start1 = (date); run {\n    let x = 1\n} | ignore; (date) - $ps_start1 }\n"),
        ("1, 2 | Measure-Command { $_ }", "[1, 2] | each --begin { let ps_start1 = (date) } --end { (date) - $ps_start1 } { run { $it } | ignore }\n"),
        ("Measure-Command -InputObject 7 -Expression { $_ }", "echo 7 | each --begin { let ps_start1 = (date) } --end { (date) - $ps_start1 } { run { $it } | ignore }\n"),
    ]);
    refuses(&[
        ("Measure-Command", "line 1: Measure-Command without a script block isn't translated"),
        ("Measure-Command $block", "line 1: Measure-Command without a script block isn't translated"),
    ]);
}

#[test]
fn portable_tee_object() {
    translates(&[
        ("1, 2 | Tee-Object -Variable kept", "[1, 2] | tee --var kept\n"),
        ("'a' | Tee-Object out.txt", "\"a\" | tee out.txt\n"),
        ("'a' | Tee-Object -FilePath out.txt -Append", "\"a\" | tee -a out.txt\n"),
        ("'a' | Tee-Object -LiteralPath out.txt", "\"a\" | tee out.txt\n"),
        ("Tee-Object -InputObject 'x' -Variable v", "echo \"x\" | tee --var v\n"),
    ]);
    refuses(&[
        ("'a' | Tee-Object -Variable $name", "line 1: Tee-Object -Variable named by a value isn't translated"),
        ("'a' | Tee-Object", "line 1: Tee-Object without a file or variable isn't translated"),
    ]);
}

#[test]
fn portable_get_unique() {
    translates(&[
        ("$x | Get-Unique", "$x | unique --adjacent\n"),
        ("$x | Get-Unique -AsString", "$x | unique --adjacent --as-string\n"),
        ("$x | Get-Unique -OnType", "$x | unique --adjacent --on-type\n"),
        ("$x | Get-Unique -CaseInsensitive", "$x | unique --adjacent -i\n"),
        ("$x | gu", "$x | unique --adjacent\n"),
        ("Get-Unique -InputObject $x", "echo $x\n"),
    ]);
}

#[test]
fn portable_variables() {
    translates(&[
        ("Set-Variable -Name a -Value 5", "let a = (5)\n"),
        ("Set-Variable a 5 -Scope Global", "global a = (5)\n"),
        ("Set-Variable a 5 -Scope Script", "script a = (5)\n"),
        ("Set-Variable -Name a", "let a = null\n"),
        ("Set-Variable -Name $n -Value 5", "ps-var set $n (5)\n"),
        ("Set-Variable a 5 -PassThru", "ps-var set --passthru a (5)\n"),
        ("Set-Variable -Name a -Value 5 -Option None", "let a = (5)\n"),
        ("sv a 1", "let a = (1)\n"),
        ("set a 1", "let a = (1)\n"),
        ("New-Variable a 5", "ps-var new a (5)\n"),
        ("New-Variable a 5 -Force -Scope Global", "ps-var new --scope Global --force a (5)\n"),
        ("nv a 1", "ps-var new a (1)\n"),
        ("Get-Variable a", "ps-var get a\n"),
        ("Get-Variable -Name a -ValueOnly", "ps-var get --value-only a\n"),
        ("Get-Variable a* -Scope Script", "ps-var get --scope Script \"a*\"\n"),
        ("Get-Variable $n -ValueOnly", "ps-var get --value-only $n\n"),
        ("gv a", "ps-var get a\n"),
        ("Clear-Variable a", "ps-var clear a\n"),
        ("Clear-Variable -Name a, b -PassThru", "ps-var clear --passthru ([\"a\", \"b\"])\n"),
        ("clv a -Scope Global", "ps-var clear --scope Global a\n"),
    ]);
    refuses(&[
        ("Set-Variable a 1 -Option ReadOnly", "line 1: Set-Variable -Option other than None isn't translated"),
        ("Set-Variable a 1 -Scope 1", "line 1: Set-Variable -Scope other than Global, Script or Local isn't translated"),
        ("Set-Variable -Value 1", "line 1: Set-Variable without a name isn't translated"),
        ("Get-Variable", "line 1: Get-Variable without a name isn't translated"),
        ("Get-Variable a -Include b", "line 1: Get-Variable -Include isn't translated"),
        ("New-Variable a 1 -Visibility Private", "line 1: New-Variable -Visibility isn't translated"),
    ]);
}

#[test]
fn portable_invoke_expression() {
    translates(&[
        ("Invoke-Expression 'npm test'", "run {\n    npm test\n}\n"),
        ("Invoke-Expression -Command '$v = 1'", "run {\n    let v = 1\n}\n"),
        ("iex $command", "run (ps-block $command)\n"),
        ("'1 + 2' | Invoke-Expression", "\"1 + 2\" | each { run (ps-block $it) }\n"),
    ]);
}

#[test]
fn portable_paths_and_contents() {
    translates(&[
        ("Convert-Path ./a", "realpath ./a\n"),
        ("Convert-Path -LiteralPath 'a b'", "realpath \"a b\"\n"),
        ("Convert-Path *.txt, *.log", "realpath *.txt *.log\n"),
        ("cvpa .", "realpath .\n"),
        ("Clear-Content a.txt", "truncate a.txt\n"),
        ("Clear-Content -Path *.log -Force", "truncate *.log\n"),
        ("Clear-Content -LiteralPath a.txt, b.txt", "truncate a.txt b.txt\n"),
        ("clc a.txt", "truncate a.txt\n"),
        ("Clear-Item Env:NAME", "unset NAME\n"),
        ("Clear-Item -Path Variable:count", "let count = null\n"),
        ("Clear-Item a.txt", "error \"Provider operation stopped because the provider does not support this operation.\"\n"),
        ("Clear-Item a.txt -ErrorAction SilentlyContinue", "error \"Provider operation stopped because the provider does not support this operation.\" 2> /dev/null\n"),
        ("Invoke-Item report.pdf", "for ps_item in (realpath report.pdf) { start $ps_item }\n"),
        ("Invoke-Item -Path *.pdf", "for ps_item in (realpath *.pdf) { start $ps_item }\n"),
        ("ii -LiteralPath 'a b.pdf'", "for ps_item in (realpath \"a b.pdf\") { start $ps_item }\n"),
    ]);
    refuses(&[
        ("Clear-Content a.txt -Filter *.txt", "line 1: Clear-Content -Filter isn't translated"),
        ("Clear-Content a.txt -Stream s", "line 1: Clear-Content -Stream isn't translated"),
        ("Clear-Content", "line 1: Clear-Content without a path isn't translated"),
        ("Clear-Item $path", "line 1: Clear-Item of a path made as the script runs isn't translated"),
        // (A name that isn't a word is refused, not written as code: `unset X; rm -rf ~` ran rm)
        ("Clear-Item 'Env:X; rm -rf ~'", "line 1: Clear-Item of the environment variable \"X; rm -rf ~\" isn't translated"),
        ("Invoke-Item a.pdf -Include *.pdf", "line 1: Invoke-Item -Include isn't translated"),
        ("Invoke-Item", "line 1: Invoke-Item without a path isn't translated"),
    ]);
}

#[test]
fn portable_data_files_and_text() {
    translates(&[
        ("ConvertFrom-StringData 'a = 1'", "from-string-data \"a = 1\"\n"),
        ("ConvertFrom-StringData -StringData $text -Delimiter ':'", "from-string-data -d \":\" $text\n"),
        ("$lines | ConvertFrom-StringData", "$lines | from-string-data\n"),
        ("Test-Json '{}'", "test-json \"{}\"\n"),
        ("Test-Json -Json $text", "test-json $text\n"),
        ("Test-Json -Path a.json", "test-json --path a.json\n"),
        ("Test-Json -LiteralPath a.json", "test-json --path a.json\n"),
        ("$text | Test-Json", "$text | test-json\n"),
        ("Import-PowerShellDataFile ./Module.psd1", "from-psd1 --path ./Module.psd1\n"),
        ("Import-PowerShellDataFile -LiteralPath $path -SkipLimitCheck", "from-psd1 --path $path\n"),
        ("Import-LocalizedData -BindingVariable s", "let s = (from-psd1 --localized --dir $scriptdir --file (basename --stem $scriptpath))\n"),
        ("Import-LocalizedData -BindingVariable s -BaseDirectory ./loc -FileName Strings -UICulture de-DE", "let s = (from-psd1 --localized --dir ./loc --file Strings --culture de-DE)\n"),
        ("$d = Import-LocalizedData -BaseDirectory loc -FileName Strings", "let d = from-psd1 --localized --dir loc --file Strings\n"),
    ]);
    refuses(&[
        ("Test-Json '{}' -Schema $schema", "line 1: Test-Json -Schema isn't translated"),
        ("Test-Json -SchemaFile s.json -Json '{}'", "line 1: Test-Json -SchemaFile isn't translated"),
        ("Import-PowerShellDataFile", "line 1: Import-PowerShellDataFile without a path isn't translated"),
        ("Import-LocalizedData -BindingVariable $name", "line 1: Import-LocalizedData -BindingVariable named by a value isn't translated"),
        ("Import-LocalizedData s -SupportedCommand Foo", "line 1: Import-LocalizedData -SupportedCommand isn't translated"),
    ]);
}

#[test]
fn portable_random_uptime_verbs() {
    translates(&[
        ("Get-SecureRandom", "random --secure\n"),
        ("Get-SecureRandom -Maximum 10 -Minimum 1", "random --secure --min 1 --max 10\n"),
        ("Get-SecureRandom -InputObject $list -Count 2", "random --secure --count 2 $list\n"),
        ("$list | Get-SecureRandom -Shuffle", "$list | random --secure --count 2147483647\n"),
        ("Get-Uptime", "uptime\n"),
        ("Get-Uptime -Since", "uptime --since\n"),
        ("Get-Verb", "verbs\n"),
        ("Get-Verb -Verb Get, Set", "verbs --verb ([\"Get\", \"Set\"])\n"),
        ("Get-Verb s* -Group Common", "verbs --verb \"s*\" --group Common\n"),
    ]);
}

#[test]
fn portable_compare_object() {
    translates(&[
        ("Compare-Object $a $b", "compare (list $a) (list $b)\n"),
        ("Compare-Object -ReferenceObject $a -DifferenceObject $b -IncludeEqual -ExcludeDifferent", "compare --include-equal --exclude-different (list $a) (list $b)\n"),
        ("Compare-Object $a $b -Property Name, Size -PassThru -CaseSensitive -SyncWindow 2", "compare --passthru -c --sync 2 --property ([\"Name\", \"Size\"]) (list $a) (list $b)\n"),
        ("$b | Compare-Object -ReferenceObject $a", "$b | compare (list $a)\n"),
    ]);
    refuses(&[
        ("Compare-Object $a $b -Culture de-DE", "line 1: Compare-Object -Culture isn't translated"),
        ("Compare-Object -DifferenceObject $b", "line 1: Compare-Object without -ReferenceObject isn't translated"),
        ("Compare-Object $a", "line 1: Compare-Object without -DifferenceObject isn't translated"),
        ("Compare-Object $a $b -Property { $_.Name }", "line 1: Compare-Object -Property other than names isn't translated"),
    ]);
}

#[test]
fn portable_aliases() {
    translates(&[
        ("Set-Alias np notepad", "ps-alias set \"np\" \"notepad\"\n"),
        ("New-Alias -Name hi -Value Write-Output -Force", "ps-alias new --force \"hi\" \"Write-Output\"\n"),
        ("Set-Alias np notepad -Option ReadOnly -PassThru", "ps-alias set --passthru --option ReadOnly \"np\" \"notepad\"\n"),
        ("Set-Alias -Name hi -Value Write-Output; hi 'there'", "ps-alias set \"hi\" \"Write-Output\"\n\"there\"\n"),
        ("Get-Alias", "ps-alias get\n"),
        ("Get-Alias np", "ps-alias get np\n"),
        ("Get-Alias -Name g* -Exclude gci", "ps-alias get --exclude gci \"g*\"\n"),
        ("Get-Alias -Definition Get-ChildItem", "ps-alias get --definition Get-ChildItem\n"),
        ("Remove-Alias np", "ps-alias remove np\n"),
        ("Remove-Alias -Name np -Force", "ps-alias remove --force np\n"),
        ("Export-Alias aliases.csv", "ps-alias export aliases.csv\n"),
        ("Export-Alias -Path aliases.ps1 -Name np -As Script -Append", "ps-alias export --as-script -a --name np aliases.ps1\n"),
        ("Import-Alias aliases.csv", "ps-alias import aliases.csv\n"),
        ("Import-Alias -Path aliases.csv -Force", "ps-alias import --force aliases.csv\n"),
    ]);
    refuses(&[
        ("Set-Alias $name notepad", "line 1: Set-Alias of a name or command made as the script runs isn't translated"),
        ("Set-Alias np notepad -Description 'Editor'", "line 1: Set-Alias -Description isn't translated"),
        ("Set-Alias np notepad -Option Constant", "line 1: Set-Alias -Option other than None, ReadOnly or AllScope isn't translated"),
        ("Export-Alias a.csv -NoClobber", "line 1: Export-Alias -NoClobber isn't translated"),
        ("Export-Alias a.csv -As Xml", "line 1: Export-Alias -As other than Csv or Script isn't translated"),
        ("Import-Alias a.csv -PassThru", "line 1: Import-Alias -PassThru isn't translated"),
        ("Remove-Alias", "line 1: Remove-Alias without a name isn't translated"),
        ("Export-Alias", "line 1: Export-Alias without a path isn't translated"),
    ]);
}

#[test]
fn portable_format_hex() {
    translates(&[
        ("'hi' | Format-Hex", "\"hi\" | hex\n"),
        ("Format-Hex -Path a.bin", "hex --path a.bin\n"),
        ("Format-Hex -LiteralPath 'a b.bin' -Count 16 -Offset 4", "hex --count 16 --offset 4 --path \"a b.bin\"\n"),
        ("Format-Hex -InputObject 255", "hex (255)\n"),
        ("Format-Hex -InputObject '\u{e9}' -Encoding Unicode", "hex -e Unicode \"\u{e9}\"\n"),
        ("fhx a.bin", "hex --path a.bin\n"),
    ]);
}

#[test]
fn portable_archives() {
    translates(&[
        ("Compress-Archive -Path src -DestinationPath out.zip", "zip out.zip src\n"),
        ("Compress-Archive -Path src/*, docs -DestinationPath out.zip -Update", "zip --update out.zip src/* docs\n"),
        ("Compress-Archive -LiteralPath 'a b' -DestinationPath out.zip -Force -CompressionLevel NoCompression -PassThru", "zip --force --passthru --store out.zip \"a b\"\n"),
        ("Compress-Archive src out.zip -CompressionLevel Fastest", "zip out.zip src\n"),
        ("Get-ChildItem *.txt | Compress-Archive -DestinationPath out.zip", "stat *.txt 2> /dev/null | sort --by is_dir -r | zip out.zip\n"),
        ("Expand-Archive out.zip", "unzip out.zip\n"),
        ("Expand-Archive -Path out.zip -DestinationPath dist -Force", "unzip --force out.zip dist\n"),
        ("Expand-Archive -LiteralPath 'a b.zip' -PassThru", "unzip --passthru \"a b.zip\"\n"),
    ]);
    refuses(&[
        ("Compress-Archive -Path src", "line 1: Compress-Archive without -DestinationPath isn't translated"),
        ("Compress-Archive -Path src -DestinationPath out.zip -CompressionLevel $level", "line 1: Compress-Archive -CompressionLevel other than Optimal, Fastest or NoCompression isn't translated"),
        ("Compress-Archive -DestinationPath out.zip", "line 1: Compress-Archive without a path isn't translated"),
        ("Expand-Archive", "line 1: Expand-Archive without a path isn't translated"),
    ]);
}

#[test]
fn portable_jobs() {
    translates(&[
        ("$j = Start-Job { npm test }", "let j = job start \"npm test\"\n"),
        ("Start-Job -ScriptBlock { param($a) $a * 2 } -ArgumentList 21 -Name doubler", "job start --name doubler --args (list (21)) \"params(a)\\n\\$a * 2\"\n"),
        ("Start-Job { \"$using:name\" } -WorkingDirectory ./src", "job start --dir ./src --using {name: $name} '\"$name\"'\n"),
        ("Start-ThreadJob { 1 } -ThrottleLimit 4", "job start --thread \"1\"\n"),
        ("Start-Job -FilePath ./build.ps1 -ArgumentList 1, 2", "job start --args (list ([1, 2])) 'run ./build.ps1 (splat $args)'\n"),
        ("$j = Start-Job { 1 }; $j.State", "let j = job start \"1\"\n(job get --id $j.Id).State\n"),
        ("Get-Job", "job get\n"),
        ("Get-Job -Id 1", "job get --id (1)\n"),
        ("Get-Job -Name Job* -State Running", "job get --name \"Job*\" --state Running\n"),
        ("Wait-Job $j", "job wait $j\n"),
        ("Wait-Job -Id 1, 3 -Timeout 5 -Any", "job wait --any --timeout (5) --id ([1, 3])\n"),
        ("$j | Wait-Job | Receive-Job", "$j | job wait | job receive\n"),
        ("Receive-Job $j -Wait -AutoRemoveJob", "job receive --wait --auto-remove $j\n"),
        ("Receive-Job -Name doubler -Keep", "job receive --keep --name doubler\n"),
        ("Stop-Job $j", "job stop $j\n"),
        ("Stop-Job -Id 1 -PassThru", "job stop --passthru --id (1)\n"),
        ("Remove-Job $j -Force", "job remove --force $j\n"),
        ("Remove-Job -State Completed", "job get --state Completed | job remove\n"),
        ("Get-Job | Remove-Job", "job get | job remove\n"),
    ]);
    refuses(&[
        ("Start-Job { 1 } -InitializationScript { 2 }", "line 1: Start-Job -InitializationScript isn't translated"),
        ("Start-Job { 1 } -Credential $c", "line 1: Start-Job -Credential isn't translated"),
        ("Start-Job $block", "line 1: Start-Job without a script block written as one isn't translated"),
        ("Get-Job -Newest 2", "line 1: Get-Job -Newest isn't translated"),
        ("Receive-Job $j -WriteJobInResults", "line 1: Receive-Job -WriteJobInResults isn't translated"),
        ("Wait-Job $j -State Completed", "line 1: Wait-Job -State isn't translated"),
    ]);
}

#[test]
fn portable_test_connection() {
    translates(&[
        ("Test-Connection example.com", "ping-host example.com\n"),
        ("Test-Connection example.com -Count 2 -Quiet", "ping-host --count 2 --quiet example.com\n"),
        ("Test-Connection -TargetName example.com -TcpPort 443", "ping-host --tcp-port 443 example.com\n"),
        ("Test-Connection example.com -IPv4 -BufferSize 64 -Delay 2 -TimeoutSeconds 3", "ping-host --timeout 3 --delay 2 --buffer 64 --ipv4 example.com\n"),
    ]);
    refuses(&[
        ("Test-Connection example.com -Traceroute", "line 1: Test-Connection -Traceroute isn't translated"),
        ("Test-Connection example.com -Repeat", "line 1: Test-Connection -Repeat isn't translated"),
        ("Test-Connection", "line 1: Test-Connection without a host isn't translated"),
    ]);
}

#[test]
fn portable_html_and_xml() {
    translates(&[
        ("$o | ConvertTo-Html", "$o | to-html\n"),
        ("$o | ConvertTo-Html -Fragment -As List", "$o | to-html --fragment --list\n"),
        ("$o | ConvertTo-Html -Property Name, Size -Title 'T' -PreContent 'a' -PostContent 'b' -Head '<style/>' -Body 'x' -CssUri s.css -Charset UTF-8 -Meta @{ a = 'b' } -Transitional", "$o | to-html --transitional --property ([\"Name\", \"Size\"]) --title \"T\" --head \"<style/>\" --body \"x\" --pre \"a\" --post \"b\" --css s.css --charset UTF-8 --meta ({a: \"b\"})\n"),
        ("ConvertTo-Html -InputObject $o", "echo $o | to-html\n"),
        ("$o | ConvertTo-Xml -As String", "$o | to-xml\n"),
        ("$o | ConvertTo-Xml -As Stream -NoTypeInformation -Depth 2", "$o | to-xml --stream --no-types --depth 2\n"),
        ("ConvertTo-Xml -InputObject $o -As String", "to-xml --input $o\n"),
        ("Select-Xml -Content $xml -XPath '//b'", "select-xml --xpath \"//b\" $xml\n"),
        ("Select-Xml -Path a.xml -XPath '/a'", "select-xml --xpath \"/a\" --path a.xml\n"),
        ("Select-Xml -LiteralPath 'a b.xml' -XPath '//c'", "select-xml --xpath \"//c\" --path \"a b.xml\"\n"),
        ("$xml | Select-Xml -XPath '//b'", "$xml | select-xml --xpath \"//b\"\n"),
    ]);
    refuses(&[
        ("$o | ConvertTo-Html -As Table2", "line 1: ConvertTo-Html -As other than Table or List isn't translated"),
        ("$o | ConvertTo-Xml", "line 1: ConvertTo-Xml -As other than String or Stream isn't translated"),
        ("$o | ConvertTo-Xml -As Document", "line 1: ConvertTo-Xml -As other than String or Stream isn't translated"),
        ("Select-Xml -Xml $doc -XPath '//b'", "line 1: Select-Xml -Xml isn't translated"),
        ("Select-Xml -Content $xml -XPath '//b' -Namespace @{ a = 'b' }", "line 1: Select-Xml -Namespace isn't translated"),
        ("Select-Xml -Content $xml", "line 1: Select-Xml without -XPath isn't translated"),
    ]);
}

#[test]
fn portable_clixml() {
    translates(&[
        ("$o | ConvertTo-CliXml", "$o | to-clixml\n"),
        ("ConvertTo-CliXml -InputObject $o -Depth 3", "to-clixml --input $o\n"),
        ("$o | Export-Clixml data.xml", "$o | to-clixml --path data.xml\n"),
        ("Export-Clixml -Path data.xml -InputObject $o -NoClobber -Force", "to-clixml --path data.xml --no-clobber --input $o\n"),
        ("Import-Clixml data.xml", "from-clixml --path data.xml\n"),
        ("Import-Clixml -LiteralPath data.xml", "from-clixml --path data.xml\n"),
        ("$text | ConvertFrom-CliXml", "$text | from-clixml\n"),
        ("ConvertFrom-CliXml -InputObject $text", "from-clixml $text\n"),
    ]);
    refuses(&[
        ("Export-Clixml -InputObject 1", "line 1: Export-Clixml without a path isn't translated"),
        ("Import-Clixml data.xml -First 1", "line 1: Import-Clixml -First isn't translated"),
        ("Import-Clixml", "line 1: Import-Clixml without a path isn't translated"),
    ]);
}

#[test]
fn portable_secrets() {
    translates(&[
        ("ConvertTo-SecureString 'p' -AsPlainText -Force", "secure new \"p\"\n"),
        ("ConvertTo-SecureString $saved", "secure read $saved\n"),
        ("ConvertFrom-SecureString $s -AsPlainText", "secure plain $s\n"),
        ("ConvertFrom-SecureString -SecureString $s", "secure save $s\n"),
        ("$s | ConvertFrom-SecureString", "$s | secure save\n"),
        ("Get-Credential", "credential\n"),
        ("Get-Credential -UserName bob -Message 'Sign in' -Title 'App'", "credential --user bob --message \"Sign in\" --title \"App\"\n"),
        ("Get-Credential bob", "credential --user bob\n"),
        ("$c.GetNetworkCredential().Password", "(credential --network (dotnet-target $c)).Password\n"),
    ]);
    refuses(&[
        ("ConvertTo-SecureString $saved -Key $key", "line 1: ConvertTo-SecureString -Key isn't translated"),
        ("ConvertFrom-SecureString $s -SecureKey $k", "line 1: ConvertFrom-SecureString -SecureKey isn't translated"),
        ("Get-Credential -Credential $cred", "line 1: Get-Credential -Credential given a credential isn't translated"),
    ]);
}

#[test]
fn portable_time_drives_and_clock() {
    translates(&[
        ("Get-TimeZone", "timezone\n"),
        ("Get-TimeZone -Id 'Europe/Berlin'", "timezone --id \"Europe/Berlin\"\n"),
        ("Get-TimeZone -Name 'Central*'", "timezone --name \"Central*\"\n"),
        ("Get-TimeZone -ListAvailable", "timezone --list\n"),
        ("Get-PSDrive", "psdrive\n"),
        ("Get-PSDrive -Name C -PSProvider FileSystem", "psdrive --name C --provider FileSystem\n"),
        ("Get-PSDrive -LiteralName Env", "psdrive --name Env\n"),
        ("gdr Temp", "psdrive --name Temp\n"),
        ("Set-Date -Date '2026-01-01'", "set-date \"2026-01-01\"\n"),
        ("Set-Date -Adjust 0", "set-date --adjust (0)\n"),
        ("Set-Date -Adjust (New-TimeSpan -Hours 1) -DisplayHint DateTime", "set-date --adjust (span --hours 1)\n"),
    ]);
    refuses(&[
        ("Get-PSDrive -LiteralName 'a*'", "line 1: Get-PSDrive -LiteralName with wildcard characters isn't translated"),
        ("Set-Date (Get-Date) -DisplayHint Date", "line 1: Set-Date -DisplayHint other than DateTime isn't translated"),
    ]);
}

#[test]
fn portable_process_and_computer() {
    translates(&[
        ("Switch-Process -WithCommand vim, a.txt", "run vim a.txt; exit $exitcode\n"),
        ("Switch-Process vim", "run vim; exit $exitcode\n"),
        ("Restart-Computer", "if $os == \"windows\" { ^shutdown /r /t 0 } else { ^shutdown -r now }\n"),
        ("Stop-Computer -Force", "if $os == \"windows\" { ^shutdown /s /t 0 /f } else { ^shutdown -P now }\n"),
        ("Restart-Computer -ComputerName localhost", "if $os == \"windows\" { ^shutdown /r /t 0 } else { ^shutdown -r now }\n"),
    ]);
    refuses(&[
        ("Restart-Computer -ComputerName server1", "line 1: Restart-Computer of another computer isn't translated"),
        ("Restart-Computer -Wait", "line 1: Restart-Computer -Wait isn't translated"),
        ("Switch-Process", "line 1: Switch-Process without a program isn't translated"),
    ]);
}

#[test]
fn portable_update_list_and_add_member() {
    translates(&[
        ("$o | Update-List -Property Tags -Add 'a' -Remove 'b'", "(let o.Tags = (update-list --add (list \"a\") --remove (list \"b\") $o.Tags); $o)\n"),
        ("$o | Update-List -Property Tags -Replace 'a', 'b'", "(let o.Tags = (update-list --replace (list ([\"a\", \"b\"])) $o.Tags); $o)\n"),
        ("$r = $o | Update-List -Property Tags -Add 'a'", "let r = (let o.Tags = (update-list --add (list \"a\") $o.Tags); $o)\n"),
        ("Add-Member -InputObject $o -NotePropertyName B -NotePropertyValue 2", "let o.B = 2\n"),
        ("Add-Member -InputObject:$o -MemberType NoteProperty -Name C -Value 3 -PassThru", "let o.C = 3; $o\n"),
        ("Add-Member -InputObject $o.Items[$i] -Name B -Value 1", "let o.Items[$i].B = 1\n"),
    ]);
    refuses(&[
        ("Update-List -InputObject $list -Add 1", "line 1: Update-List other than $object | Update-List -Property isn't translated"),
        ("Add-Member -InputObject", "line 1: Add-Member -InputObject without a value isn't translated"),
    ]);
}

#[test]
fn portable_send_mail() {
    translates(&[
        ("Send-MailMessage -To a@b.c -From d@e.f -Subject s -Body b -SmtpServer smtp.example.com", "print --warning \"The command 'Send-MailMessage' is obsolete. This cmdlet does not guarantee secure connections to SMTP servers. While there is no immediate replacement available in PowerShell, we recommend you do not use Send-MailMessage at this time. See https://aka.ms/SendMailMessage for more information.\"; mail --from d@e.f --to a@b.c --subject s --body b --server smtp.example.com\n"),
        ("Send-MailMessage -To a@b.c, x@y.z -Cc c@d.e -Bcc f@g.h -From d@e.f -Subject s -Body '<b>b</b>' -BodyAsHtml -Attachments a.txt -Priority High -Port 587 -UseSsl -Credential $cred", "print --warning \"The command 'Send-MailMessage' is obsolete. This cmdlet does not guarantee secure connections to SMTP servers. While there is no immediate replacement available in PowerShell, we recommend you do not use Send-MailMessage at this time. See https://aka.ms/SendMailMessage for more information.\"; mail --from d@e.f --to ([\"a@b.c\", \"x@y.z\"]) --subject s --body \"<b>b</b>\" --cc c@d.e --bcc f@g.h --attach a.txt --priority High --port 587 --credential $cred --server $psemailserver --html --ssl\n"),
        ("Send-MailMessage -To a@b.c -From d@e.f -Subject s", "print --warning \"The command 'Send-MailMessage' is obsolete. This cmdlet does not guarantee secure connections to SMTP servers. While there is no immediate replacement available in PowerShell, we recommend you do not use Send-MailMessage at this time. See https://aka.ms/SendMailMessage for more information.\"; mail --from d@e.f --to a@b.c --subject s --server $psemailserver\n"),
    ]);
    refuses(&[
        ("Send-MailMessage -To a@b.c -From d@e.f -Subject s -DeliveryNotificationOption OnSuccess", "line 1: Send-MailMessage -DeliveryNotificationOption isn't translated"),
    ]);
}

#[test]
fn windows_firewall_rules_through_netsh() {
    translates(&[
        ("Enable-NetFirewallRule -DisplayName 'App'", "netsh advfirewall firewall set rule \"name=App\" new enable=yes\n"),
        ("Disable-NetFirewallRule -DisplayName 'App'", "netsh advfirewall firewall set rule \"name=App\" new enable=no\n"),
        ("Disable-NetFirewallRule -DisplayGroup 'Remote Desktop'", "netsh advfirewall firewall set rule \"group=Remote Desktop\" new enable=no\n"),
        ("Remove-NetFirewallRule -DisplayName 'App' -ErrorAction SilentlyContinue", "netsh advfirewall firewall delete rule \"name=App\" 2> /dev/null\n"),
        ("Set-NetFirewallRule -DisplayName 'App' -Enabled False -Action Block -LocalPort 80, 443 -Protocol TCP", "netsh advfirewall firewall set rule \"name=App\" new enable=no \"action=block\" \"protocol=TCP\" \"localport=80,443\"\n"),
        ("Set-NetFirewallRule -DisplayName $name -NewDisplayName 'App 2' -Profile Domain", "netsh advfirewall firewall set rule (\"name=\" + (str $name)) new \"name=App 2\" \"profile=domain\"\n"),
    ]);
    refuses(&[
        ("Enable-NetFirewallRule -Name 'RemoteDesktop-UserMode-In-TCP'", "line 1: Enable-NetFirewallRule -Name isn't translated; line 1: Enable-NetFirewallRule without -DisplayName or -DisplayGroup isn't translated"),
        ("Enable-NetFirewallRule -DisplayName 'App' -Action Allow", "line 1: Enable-NetFirewallRule -Action isn't translated"),
        ("Set-NetFirewallRule -DisplayName 'App'", "line 1: Set-NetFirewallRule without a setting to change isn't translated"),
        ("Set-NetFirewallRule -DisplayName 'App' -Enabled $on", "line 1: Set-NetFirewallRule -Enabled other than True or False isn't translated"),
        ("Remove-NetFirewallRule", "line 1: Remove-NetFirewallRule without -DisplayName or -DisplayGroup isn't translated"),
        ("Set-NetFirewallRule -DisplayName 'App' -Direction Inbound", "line 1: Set-NetFirewallRule -Direction isn't translated; line 1: Set-NetFirewallRule without a setting to change isn't translated"),
    ]);
}

#[test]
fn windows_test_netconnection() {
    translates(&[
        ("Test-NetConnection example.com -Port 443 -InformationLevel Quiet", "ping-host --tcp-port 443 example.com\n"),
        ("Test-NetConnection -ComputerName example.com -InformationLevel Quiet", "ping-host --quiet --count 1 example.com\n"),
        ("Test-NetConnection example.com -CommonTCPPort HTTP -InformationLevel Quiet", "ping-host --tcp-port 80 example.com\n"),
        ("tnc example.com -CommonTCPPort RDP -InformationLevel Quiet", "ping-host --tcp-port 3389 example.com\n"),
    ]);
    refuses(&[
        ("Test-NetConnection example.com -Port 443", "line 1: Test-NetConnection without -InformationLevel Quiet isn't translated"),
        ("Test-NetConnection example.com -TraceRoute -InformationLevel Quiet", "line 1: Test-NetConnection -TraceRoute isn't translated"),
        ("Test-NetConnection example.com -CommonTCPPort FTP -InformationLevel Quiet", "line 1: Test-NetConnection -CommonTCPPort FTP isn't translated"),
    ]);
}

/// PowerShell's cmdlets that have no meaning outside PowerShell's own host (its history, debugger, remoting, format
/// and type data, module and package system, help, providers, events, PSReadLine, Az, Hyper-V, BitLocker, AppX and
/// Defender) stay refused, so a program runs PowerShell itself for them (Pester's are the runner's, and refused
/// without it: see tests_pester).
#[test]
fn cmdlets_of_powershells_own_host_stay_refused() {
    refuses(&[
        ("add-appxpackage", "line 1: the cmdlet add-appxpackage isn't translated"),
        ("add-history", "line 1: the cmdlet add-history isn't translated"),
        ("add-mppreference", "line 1: the cmdlet add-mppreference isn't translated"),
        ("add-type", "line 1: the cmdlet add-type isn't translated"),
        ("clear-history", "line 1: the cmdlet clear-history isn't translated"),
        ("compress-psresource", "line 1: the cmdlet compress-psresource isn't translated"),
        ("connect-azaccount", "line 1: the cmdlet connect-azaccount isn't translated"),
        ("debug-job", "line 1: the cmdlet debug-job isn't translated"),
        ("debug-process", "line 1: the cmdlet debug-process isn't translated"),
        ("debug-runspace", "line 1: the cmdlet debug-runspace isn't translated"),
        ("disable-experimentalfeature", "line 1: the cmdlet disable-experimentalfeature isn't translated"),
        ("disable-psbreakpoint", "line 1: the cmdlet disable-psbreakpoint isn't translated"),
        ("disable-runspacedebug", "line 1: the cmdlet disable-runspacedebug isn't translated"),
        ("disconnect-azaccount", "line 1: the cmdlet disconnect-azaccount isn't translated"),
        ("enable-experimentalfeature", "line 1: the cmdlet enable-experimentalfeature isn't translated"),
        ("enable-psbreakpoint", "line 1: the cmdlet enable-psbreakpoint isn't translated"),
        ("enable-runspacedebug", "line 1: the cmdlet enable-runspacedebug isn't translated"),
        ("enter-pshostprocess", "line 1: the cmdlet enter-pshostprocess isn't translated"),
        ("enter-pssession", "line 1: the cmdlet enter-pssession isn't translated"),
        ("exit-pshostprocess", "line 1: the cmdlet exit-pshostprocess isn't translated"),
        ("exit-pssession", "line 1: the cmdlet exit-pssession isn't translated"),
        ("export-formatdata", "line 1: the cmdlet export-formatdata isn't translated"),
        ("export-pssession", "line 1: the cmdlet export-pssession isn't translated"),
        ("find-command", "line 1: the cmdlet find-command isn't translated"),
        ("find-dscresource", "line 1: the cmdlet find-dscresource isn't translated"),
        ("find-module", "line 1: the cmdlet find-module isn't translated"),
        ("find-package", "line 1: the cmdlet find-package isn't translated"),
        ("find-packageprovider", "line 1: the cmdlet find-packageprovider isn't translated"),
        ("find-psresource", "line 1: the cmdlet find-psresource isn't translated"),
        ("find-rolecapability", "line 1: the cmdlet find-rolecapability isn't translated"),
        ("find-script", "line 1: the cmdlet find-script isn't translated"),
        ("format-custom", "line 1: the cmdlet format-custom isn't translated"),
        ("get-appxpackage", "line 1: the cmdlet get-appxpackage isn't translated"),
        ("get-azcontext", "line 1: the cmdlet get-azcontext isn't translated"),
        ("get-azsubscription", "line 1: the cmdlet get-azsubscription isn't translated"),
        ("get-bitlockervolume", "line 1: the cmdlet get-bitlockervolume isn't translated"),
        ("get-credsfromcredentialprovider", "line 1: the cmdlet get-credsfromcredentialprovider isn't translated"),
        ("get-event", "line 1: the cmdlet get-event isn't translated"),
        ("get-eventsubscriber", "line 1: the cmdlet get-eventsubscriber isn't translated"),
        ("get-experimentalfeature", "line 1: the cmdlet get-experimentalfeature isn't translated"),
        ("get-formatdata", "line 1: the cmdlet get-formatdata isn't translated"),
        ("get-help", "line 1: the cmdlet get-help isn't translated"),
        ("get-history", "line 1: the cmdlet get-history isn't translated"),
        ("get-installedmodule", "line 1: the cmdlet get-installedmodule isn't translated"),
        ("get-installedpsresource", "line 1: the cmdlet get-installedpsresource isn't translated"),
        ("get-installedscript", "line 1: the cmdlet get-installedscript isn't translated"),
        ("get-markdownoption", "line 1: the cmdlet get-markdownoption isn't translated"),
        ("get-mppreference", "line 1: the cmdlet get-mppreference isn't translated"),
        ("get-package", "line 1: the cmdlet get-package isn't translated"),
        ("get-packageprovider", "line 1: the cmdlet get-packageprovider isn't translated"),
        ("get-packagesource", "line 1: the cmdlet get-packagesource isn't translated"),
        ("get-psbreakpoint", "line 1: the cmdlet get-psbreakpoint isn't translated"),
        ("get-pscallstack", "line 1: the cmdlet get-pscallstack isn't translated"),
        ("get-pshostprocessinfo", "line 1: the cmdlet get-pshostprocessinfo isn't translated"),
        ("get-psprovider", "line 1: the cmdlet get-psprovider isn't translated"),
        ("get-psreadlinekeyhandler", "line 1: the cmdlet get-psreadlinekeyhandler isn't translated"),
        ("get-psreadlineoption", "line 1: the cmdlet get-psreadlineoption isn't translated"),
        ("get-psrepository", "line 1: the cmdlet get-psrepository isn't translated"),
        ("get-psresourcerepository", "line 1: the cmdlet get-psresourcerepository isn't translated"),
        ("get-psscriptfileinfo", "line 1: the cmdlet get-psscriptfileinfo isn't translated"),
        ("get-pssession", "line 1: the cmdlet get-pssession isn't translated"),
        ("get-pssubsystem", "line 1: the cmdlet get-pssubsystem isn't translated"),
        ("get-runspace", "line 1: the cmdlet get-runspace isn't translated"),
        ("get-runspacedebug", "line 1: the cmdlet get-runspacedebug isn't translated"),
        ("get-tracesource", "line 1: the cmdlet get-tracesource isn't translated"),
        ("get-typedata", "line 1: the cmdlet get-typedata isn't translated"),
        ("get-vm", "line 1: the cmdlet get-vm isn't translated"),
        ("import-packageprovider", "line 1: the cmdlet import-packageprovider isn't translated"),
        ("import-psgetrepository", "line 1: the cmdlet import-psgetrepository isn't translated"),
        ("import-pssession", "line 1: the cmdlet import-pssession isn't translated"),
        ("install-package", "line 1: the cmdlet install-package isn't translated"),
        ("install-packageprovider", "line 1: the cmdlet install-packageprovider isn't translated"),
        ("install-script", "line 1: the cmdlet install-script isn't translated"),
        ("invoke-history", "line 1: the cmdlet invoke-history isn't translated"),
        ("new-event", "line 1: the cmdlet new-event isn't translated"),
        ("new-module", "line 1: the cmdlet new-module isn't translated"),
        ("new-modulemanifest", "line 1: the cmdlet new-modulemanifest isn't translated"),
        ("new-psdrive", "line 1: the cmdlet new-psdrive isn't translated"),
        ("new-psrolecapabilityfile", "line 1: the cmdlet new-psrolecapabilityfile isn't translated"),
        ("new-psscriptfileinfo", "line 1: the cmdlet new-psscriptfileinfo isn't translated"),
        ("new-pssession", "line 1: the cmdlet new-pssession isn't translated"),
        ("new-pssessionconfigurationfile", "line 1: the cmdlet new-pssessionconfigurationfile isn't translated"),
        ("new-pssessionoption", "line 1: the cmdlet new-pssessionoption isn't translated"),
        ("new-pstransportoption", "line 1: the cmdlet new-pstransportoption isn't translated"),
        ("new-scriptfileinfo", "line 1: the cmdlet new-scriptfileinfo isn't translated"),
        ("new-vm", "line 1: the cmdlet new-vm isn't translated"),
        ("publish-module", "line 1: the cmdlet publish-module isn't translated"),
        ("publish-psresource", "line 1: the cmdlet publish-psresource isn't translated"),
        ("publish-script", "line 1: the cmdlet publish-script isn't translated"),
        ("register-argumentcompleter", "line 1: the cmdlet register-argumentcompleter isn't translated"),
        ("register-engineevent", "line 1: the cmdlet register-engineevent isn't translated"),
        ("register-objectevent", "line 1: the cmdlet register-objectevent isn't translated"),
        ("register-packagesource", "line 1: the cmdlet register-packagesource isn't translated"),
        ("register-psrepository", "line 1: the cmdlet register-psrepository isn't translated"),
        ("register-psresourcerepository", "line 1: the cmdlet register-psresourcerepository isn't translated"),
        ("remove-appxpackage", "line 1: the cmdlet remove-appxpackage isn't translated"),
        ("remove-event", "line 1: the cmdlet remove-event isn't translated"),
        ("remove-module", "line 1: the cmdlet remove-module isn't translated"),
        ("remove-psbreakpoint", "line 1: the cmdlet remove-psbreakpoint isn't translated"),
        ("remove-psdrive", "line 1: the cmdlet remove-psdrive isn't translated"),
        ("remove-psreadlinekeyhandler", "line 1: the cmdlet remove-psreadlinekeyhandler isn't translated"),
        ("remove-pssession", "line 1: the cmdlet remove-pssession isn't translated"),
        ("remove-typedata", "line 1: the cmdlet remove-typedata isn't translated"),
        ("reset-psresourcerepository", "line 1: the cmdlet reset-psresourcerepository isn't translated"),
        ("save-help", "line 1: the cmdlet save-help isn't translated"),
        ("save-module", "line 1: the cmdlet save-module isn't translated"),
        ("save-package", "line 1: the cmdlet save-package isn't translated"),
        ("save-psresource", "line 1: the cmdlet save-psresource isn't translated"),
        ("save-script", "line 1: the cmdlet save-script isn't translated"),
        ("set-azcontext", "line 1: the cmdlet set-azcontext isn't translated"),
        ("set-markdownoption", "line 1: the cmdlet set-markdownoption isn't translated"),
        ("set-mppreference", "line 1: the cmdlet set-mppreference isn't translated"),
        ("set-packagesource", "line 1: the cmdlet set-packagesource isn't translated"),
        ("set-psbreakpoint", "line 1: the cmdlet set-psbreakpoint isn't translated"),
        ("set-psdebug", "line 1: the cmdlet set-psdebug isn't translated"),
        ("set-psreadlinekeyhandler", "line 1: the cmdlet set-psreadlinekeyhandler isn't translated"),
        ("set-psreadlineoption", "line 1: the cmdlet set-psreadlineoption isn't translated"),
        ("set-psrepository", "line 1: the cmdlet set-psrepository isn't translated"),
        ("set-psresourcerepository", "line 1: the cmdlet set-psresourcerepository isn't translated"),
        ("set-tracesource", "line 1: the cmdlet set-tracesource isn't translated"),
        ("show-markdown", "line 1: the cmdlet show-markdown isn't translated"),
        ("start-vm", "line 1: the cmdlet start-vm isn't translated"),
        ("stop-vm", "line 1: the cmdlet stop-vm isn't translated"),
        ("test-modulemanifest", "line 1: the cmdlet test-modulemanifest isn't translated"),
        ("test-psscriptfileinfo", "line 1: the cmdlet test-psscriptfileinfo isn't translated"),
        ("test-scriptfileinfo", "line 1: the cmdlet test-scriptfileinfo isn't translated"),
        ("trace-command", "line 1: the cmdlet trace-command isn't translated"),
        ("uninstall-package", "line 1: the cmdlet uninstall-package isn't translated"),
        ("uninstall-script", "line 1: the cmdlet uninstall-script isn't translated"),
        ("unregister-event", "line 1: the cmdlet unregister-event isn't translated"),
        ("unregister-packagesource", "line 1: the cmdlet unregister-packagesource isn't translated"),
        ("unregister-psrepository", "line 1: the cmdlet unregister-psrepository isn't translated"),
        ("unregister-psresourcerepository", "line 1: the cmdlet unregister-psresourcerepository isn't translated"),
        ("update-formatdata", "line 1: the cmdlet update-formatdata isn't translated"),
        ("update-help", "line 1: the cmdlet update-help isn't translated"),
        ("update-modulemanifest", "line 1: the cmdlet update-modulemanifest isn't translated"),
        ("update-psmodulemanifest", "line 1: the cmdlet update-psmodulemanifest isn't translated"),
        ("update-psscriptfileinfo", "line 1: the cmdlet update-psscriptfileinfo isn't translated"),
        ("update-script", "line 1: the cmdlet update-script isn't translated"),
        ("update-scriptfileinfo", "line 1: the cmdlet update-scriptfileinfo isn't translated"),
        ("update-typedata", "line 1: the cmdlet update-typedata isn't translated"),
        ("wait-debugger", "line 1: the cmdlet wait-debugger isn't translated"),
        ("wait-event", "line 1: the cmdlet wait-event isn't translated"),
    ]);
}

/// Windows' own cmdlets with nothing in Proxy Terminal that does the same (services, scheduled tasks, local users,
/// disks, certificates, the network's settings, the event log of Windows PowerShell, a registry key's properties
/// copied or renamed) stay refused.
#[test]
fn windows_cmdlets_without_an_equivalent_stay_refused() {
    refuses(&[
        ("add-localgroupmember", "line 1: the cmdlet add-localgroupmember isn't translated"),
        ("clear-eventlog", "line 1: the cmdlet clear-eventlog isn't translated"),
        ("clear-itemproperty", "line 1: the cmdlet clear-itemproperty isn't translated"),
        ("copy-itemproperty", "line 1: the cmdlet copy-itemproperty isn't translated"),
        ("disable-windowsoptionalfeature", "line 1: the cmdlet disable-windowsoptionalfeature isn't translated"),
        ("dismount-diskimage", "line 1: the cmdlet dismount-diskimage isn't translated"),
        ("enable-windowsoptionalfeature", "line 1: the cmdlet enable-windowsoptionalfeature isn't translated"),
        ("export-pfxcertificate", "line 1: the cmdlet export-pfxcertificate isn't translated"),
        ("get-authenticodesignature", "line 1: the cmdlet get-authenticodesignature isn't translated"),
        ("get-certificate", "line 1: the cmdlet get-certificate isn't translated"),
        ("get-computerinfo", "line 1: the cmdlet get-computerinfo isn't translated"),
        ("get-counter", "line 1: the cmdlet get-counter isn't translated"),
        ("get-disk", "line 1: the cmdlet get-disk isn't translated"),
        ("get-dnsclientserveraddress", "line 1: the cmdlet get-dnsclientserveraddress isn't translated"),
        ("get-eventlog", "line 1: the cmdlet get-eventlog isn't translated"),
        ("get-hotfix", "line 1: the cmdlet get-hotfix isn't translated"),
        ("get-localgroup", "line 1: the cmdlet get-localgroup isn't translated"),
        ("get-localuser", "line 1: the cmdlet get-localuser isn't translated"),
        ("get-netadapter", "line 1: the cmdlet get-netadapter isn't translated"),
        ("get-netfirewallrule", "line 1: the cmdlet get-netfirewallrule isn't translated"),
        ("get-netipaddress", "line 1: the cmdlet get-netipaddress isn't translated"),
        ("get-netipconfiguration", "line 1: the cmdlet get-netipconfiguration isn't translated"),
        ("get-netroute", "line 1: the cmdlet get-netroute isn't translated"),
        ("get-partition", "line 1: the cmdlet get-partition isn't translated"),
        ("get-printer", "line 1: the cmdlet get-printer isn't translated"),
        ("get-scheduledtask", "line 1: the cmdlet get-scheduledtask isn't translated"),
        ("get-service", "line 1: the cmdlet get-service isn't translated"),
        ("get-tpm", "line 1: the cmdlet get-tpm isn't translated"),
        ("get-volume", "line 1: the cmdlet get-volume isn't translated"),
        ("get-windowsoptionalfeature", "line 1: the cmdlet get-windowsoptionalfeature isn't translated"),
        ("import-pfxcertificate", "line 1: the cmdlet import-pfxcertificate isn't translated"),
        ("invoke-cimmethod", "line 1: the cmdlet invoke-cimmethod isn't translated"),
        ("invoke-trustedsigning", "line 1: the cmdlet invoke-trustedsigning isn't translated"),
        ("invoke-wmimethod", "line 1: the cmdlet invoke-wmimethod isn't translated"),
        ("mount-diskimage", "line 1: the cmdlet mount-diskimage isn't translated"),
        ("move-itemproperty", "line 1: the cmdlet move-itemproperty isn't translated"),
        ("new-ciminstance", "line 1: the cmdlet new-ciminstance isn't translated"),
        ("new-localuser", "line 1: the cmdlet new-localuser isn't translated"),
        ("new-netipaddress", "line 1: the cmdlet new-netipaddress isn't translated"),
        ("new-selfsignedcertificate", "line 1: the cmdlet new-selfsignedcertificate isn't translated"),
        ("new-service", "line 1: the cmdlet new-service isn't translated"),
        ("register-scheduledtask", "line 1: the cmdlet register-scheduledtask isn't translated"),
        ("remove-service", "line 1: the cmdlet remove-service isn't translated"),
        ("rename-computer", "line 1: the cmdlet rename-computer isn't translated"),
        ("rename-itemproperty", "line 1: the cmdlet rename-itemproperty isn't translated"),
        ("resolve-dnsname", "line 1: the cmdlet resolve-dnsname isn't translated"),
        ("restart-service", "line 1: the cmdlet restart-service isn't translated"),
        ("resume-service", "line 1: the cmdlet resume-service isn't translated"),
        ("set-authenticodesignature", "line 1: the cmdlet set-authenticodesignature isn't translated"),
        ("set-dnsclientserveraddress", "line 1: the cmdlet set-dnsclientserveraddress isn't translated"),
        ("set-service", "line 1: the cmdlet set-service isn't translated"),
        ("start-scheduledtask", "line 1: the cmdlet start-scheduledtask isn't translated"),
        ("start-service", "line 1: the cmdlet start-service isn't translated"),
        ("stop-service", "line 1: the cmdlet stop-service isn't translated"),
        ("suspend-service", "line 1: the cmdlet suspend-service isn't translated"),
        ("unregister-scheduledtask", "line 1: the cmdlet unregister-scheduledtask isn't translated"),
        ("write-eventlog", "line 1: the cmdlet write-eventlog isn't translated"),
    ]);
}

/// Portable cmdlets whose work needs what Proxy Terminal hasn't: Markdig's HTML for Markdown, PowerShell's own
/// ErrorRecords for Get-Error, and PKCS#12 and CMS cryptography for certificates and encrypted messages.
#[test]
fn portable_cmdlets_needing_net_libraries_stay_refused() {
    refuses(&[
        ("convertfrom-markdown", "line 1: the cmdlet convertfrom-markdown isn't translated"),
        ("get-cmsmessage", "line 1: the cmdlet get-cmsmessage isn't translated"),
        ("get-error", "line 1: the cmdlet get-error isn't translated"),
        ("get-pfxcertificate", "line 1: the cmdlet get-pfxcertificate isn't translated"),
        ("protect-cmsmessage", "line 1: the cmdlet protect-cmsmessage isn't translated"),
        ("unprotect-cmsmessage", "line 1: the cmdlet unprotect-cmsmessage isn't translated"),
    ]);
}

/// Invoke-Item opens each file with the program the computer opens it with; Restart- and Stop-Computer run the
/// computer's shutdown, as PowerShell does on Linux and macOS.
#[test]
fn files_opened_and_the_computer_restarted_run_the_computers_own_programs() {
    use crate::system::played::Played;
    let dir = crate::testing::temp_dir("opened");
    std::fs::write(dir.join("a.txt"), "a").unwrap();
    std::fs::write(dir.join("b.txt"), "b").unwrap();
    let mut played = Played::default().with("xdg-open", |_, _, _, _| 0).with("shutdown", |_, _, _, _| 0);
    played.os = "linux";
    let script = super::tests::t("Invoke-Item *.txt\nRestart-Computer\nStop-Computer");
    let (_, err, _, played) = crate::builtins::testkit::run_on(&dir, played, &script);
    assert_eq!(err, "");
    let opened: Vec<Vec<String>> = played.started.lock().unwrap().iter().map(|(s, _)| s.args.clone()).collect();
    let path = |name: &str| crate::value::path_text(&dir.join(name));
    assert_eq!(opened, [vec![path("a.txt")], vec![path("b.txt")]]);
    let calls: Vec<String> = played.calls().iter().map(|s| format!("{} {}", s.program, s.args.join(" "))).collect();
    // ($os is the played Linux, whichever computer runs the tests)
    assert_eq!(calls, ["shutdown -r now", "shutdown -P now"]);
}

/// Select-Object -SkipLast leaves out the last items (2026-12-10: Task Proxy's list of Pester's tests, which takes
/// each test's blocks so, wasn't translated).
#[test]
fn select_object_skips_the_last_items() {
    let dir = crate::testing::temp_dir("skip-last");
    assert_eq!(super::tests::ran(&dir, "@(1, 2, 3, 4) | Select-Object -SkipLast 1\n@('a', 'b') | Select-Object -SkipLast 2\n"), "1\n2\n3\n");
}

/// Text handed to PowerShell in single quotes has PowerShell's curly single quotes doubled too, which PowerShell also
/// ends such text at: a module named `x’; Remove-Item ~ -Recurse; ’` ran the Remove-Item.
#[test]
fn text_handed_to_powershell_doubles_every_single_quote() {
    translates(&[(
        "Install-Module 'x\u{2019}\u{2019}; Remove-Item ~ -Recurse; \u{2018}\u{2018}'",
        "pwsh -NoProfile -Command \"Install-Module 'x\u{2019}\u{2019}; Remove-Item ~ -Recurse; \u{2018}\u{2018}'\"\n",
    )]);
}

/// Patterns, names and addresses given bare with a wildcard are the cmdlet's to read, never matched to files first,
/// and -LiteralPath's wildcards are its name: Select-String's `foo*` was matched to the folder's files, and its
/// -LiteralPath, Get-FileHash's -Path and -LiteralPath were taken alike.
#[test]
fn wildcards_reach_the_cmdlet_that_reads_them() {
    translates(&[
        ("Select-String foo* a.txt", "match-lines --show \"foo*\" --path a.txt\n"),
        ("Select-String -Pattern x -LiteralPath 'a[1].txt'", "match-lines --show x --path \"a[1].txt\"\n"),
        ("Select-String -Pattern x -Path '*.txt'", "match-lines --show x --path *.txt\n"),
        ("Stop-Process -Name note*", "ps --name \"note*\" | kill\n"),
        ("Get-Process -Name note*", "ps --name \"note*\"\n"),
        ("Get-FileHash -Path '*.zip'", "hash --file *.zip\n"),
        ("Get-FileHash -LiteralPath '*.zip'", "hash --file \"*.zip\"\n"),
        ("Invoke-RestMethod https://x.test/a?b=1", "fetch --rest \"https://x.test/a?b=1\"\n"),
    ]);
}

/// Move-Item without -Force keeps a file already at the destination, failing; translated, it replaced it.
#[test]
fn a_translated_move_keeps_a_file_already_there() {
    let dir = crate::testing::temp_dir("move-keeps");
    std::fs::write(dir.join("a.txt"), "moved").unwrap();
    std::fs::write(dir.join("b.txt"), "kept").unwrap();
    let text = crate::translate::powershell("Move-Item a.txt b.txt\n[IO.File]::Move('a.txt', 'b.txt')").unwrap().text;
    let (_, err, _) = crate::testing::run(&dir, &text);
    assert!(err.contains("already exists"), "{err}");
    assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "kept");
    assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "moved");
}

/// What makes a command only say what it would do, or ask first, is refused, so PowerShell itself runs the script
/// (2026-12-22: it was passed over, and the files were deleted). Turned off, it's nothing to do.
#[test]
fn asking_first_and_a_what_if_preference_are_refused() {
    refuses(&[
        ("$WhatIfPreference = $true", "line 1: $WhatIfPreference set to something other than $false isn't translated"),
        ("$ConfirmPreference = 'Low'", "line 1: $ConfirmPreference set to something other than None or High isn't translated"),
        ("Remove-Item a.txt -Confirm", "line 1: Remove-Item -Confirm isn't translated"),
        ("Get-Item a.txt | Remove-Item -Confirm:$true", "line 1: Remove-Item -Confirm isn't translated"),
        ("Remove-Item a.txt -Confirm:$ask", "line 1: Remove-Item -Confirm isn't translated"),
    ]);
    assert_eq!(super::tests::t("$WhatIfPreference = $false"), "");
}
