//! A copy of the log that can be attached to a public bug report: without the names of the
//! user and the computer, and without network addresses. Game titles and folders stay.

use std::net::{Ipv4Addr, Ipv6Addr};

const USER: &str = "<user>";
const ADDRESS: &str = "<address>";
/// They are the same for everyone and tell a cable from Wi-Fi: this PC, then consoles on the USB cable (nearby.rs).
const KNOWN: [Ipv4Addr; 3] = [Ipv4Addr::LOCALHOST, Ipv4Addr::new(10, 42, 0, 1), Ipv4Addr::new(10, 55, 0, 2)];

/// Names to hide wherever they stand: the user, their profile folder and the computer.
pub fn own_names() -> Vec<String> {
    let var = |k: &str| std::env::var(k).unwrap_or_default();
    let folder = |k: &str| var(k).trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or_default().to_string();
    // The first of each pair is set on Windows, the second on a Mac.
    vec![var("USERNAME"), var("USER"), folder("USERPROFILE"), folder("HOME"), var("COMPUTERNAME"), host_name()]
}

#[cfg(windows)]
fn host_name() -> String {
    String::new()
}

/// The computer's name on the network, without the `.local` a Mac adds.
#[cfg(unix)]
fn host_name() -> String {
    let mut b = [0u8; 256];
    // SAFETY: `b` is as long as said; its last byte stays zero.
    unsafe { libc::gethostname(b.as_mut_ptr().cast(), b.len() - 1) };
    let name = String::from_utf8_lossy(&b).trim_end_matches('\0').to_string();
    let name = name.split('.').next().unwrap_or_default();
    // Everyone has this one, and it stays in addresses.
    if name.eq_ignore_ascii_case("localhost") { String::new() } else { name.into() }
}

/// Cleans the log line by line and keeps the last `max` bytes, in whole lines.
pub fn make(log: &str, names: &[String], max: usize) -> String {
    let mut names: Vec<Vec<char>> = names.iter().map(|n| n.trim().chars().collect()).filter(|n: &Vec<char>| n.len() >= 3).collect();
    // The longest first: one may be a part of another.
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    let mut lines: Vec<String> = vec![];
    let mut size = 0;
    for line in log.lines().rev() {
        let line = clean(line, &names) + "\r\n";
        size += line.len();
        if size > max {
            break;
        }
        lines.push(line);
    }
    lines.reverse();
    lines.concat()
}

fn clean(line: &str, names: &[Vec<char>]) -> String {
    let line = hosts(&line.chars().collect::<Vec<_>>());
    let line = profiles(&line);
    let line = names.iter().fold(line, |l, n| whole_word(&l, n));
    addresses(&line)
}

fn slash(c: char) -> bool {
    c == '\\' || c == '/'
}

fn same(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

fn starts(s: &[char], with: &[char]) -> bool {
    s.len() >= with.len() && s.iter().zip(with).all(|(&a, &b)| same(a, b))
}

fn push(out: &mut Vec<char>, s: &str) {
    out.extend(s.chars());
}

/// Host names in the addresses of consoles and in network paths (`\\server\games`).
/// Sites on the internet stay: they are the same for everyone.
fn hosts(s: &[char]) -> Vec<char> {
    let http: Vec<char> = "http://".chars().collect();
    let https: Vec<char> = "https://".chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < s.len() {
        let scheme = [&http, &https].into_iter().find(|p| starts(&s[i..], p)).map(|p| p.len());
        if let Some(n) = scheme {
            out.extend(&s[i..i + n]);
            i += n;
            let end = i + s[i..].iter().take_while(|&&c| !slash(c) && !c.is_whitespace() && !"\"'<>?#,;()|".contains(c)).count();
            let whole: String = s[i..end].iter().collect();
            let at = whole.rsplit_once('@').map_or(whole.as_str(), |(_, h)| h);
            let (host, port) = if at.starts_with('[') {
                at.find(']').map_or((at, ""), |b| at.split_at(b + 1))
            } else {
                at.find(':').map_or((at, ""), |c| at.split_at(c))
            };
            // Numeric ones are left to addresses().
            let numeric = host.trim_end_matches('.').parse::<Ipv4Addr>().is_ok();
            push(&mut out, if numeric || host.eq_ignore_ascii_case("localhost") || (n == https.len() && public(host)) { host } else { ADDRESS });
            push(&mut out, port);
            i = end;
            continue;
        }
        // Two slashes, or four in {:?}, that do not go on from a path.
        let run = s[i..].iter().take_while(|&&c| c == '\\').count();
        let fresh = i == 0 || s[i - 1].is_whitespace() || "\"'([=".contains(s[i - 1]);
        if (run == 2 || run == 4) && fresh {
            out.extend(&s[i..i + run]);
            i += run;
            let end = i + s[i..].iter().take_while(|&&c| !slash(c) && !"\"<>|:*".contains(c)).count();
            // `\\?\C:\` and `\\.\` are not servers.
            if end < s.len() && slash(s[end]) && !matches!(s[i..end], ['?'] | ['.']) {
                push(&mut out, ADDRESS);
                i = end;
            }
            continue;
        }
        if run > 0 {
            out.extend(&s[i..i + run]);
            i += run;
            continue;
        }
        out.push(s[i]);
        i += 1;
    }
    out
}

fn public(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    let end = host.rsplit('.').next().unwrap_or_default();
    host.contains('.') && end.chars().all(|c| c.is_ascii_alphabetic()) && !["local", "lan", "home", "internal", "arpa", "localdomain"].contains(&end)
}

/// The folder after `\Users\`, however the slashes are written.
fn profiles(s: &[char]) -> Vec<char> {
    let users: Vec<char> = "users".chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < s.len() {
        if i > 0 && slash(s[i - 1]) && starts(&s[i..], &users) {
            let after = i + users.len();
            let name = after + s[after..].iter().take_while(|&&c| slash(c)).count();
            let end = name + s[name..].iter().take_while(|&&c| !slash(c) && !":*?\"<>|".contains(c)).count();
            if name > after && end > name {
                out.extend(&s[i..name]);
                let public = s[name..end].iter().collect::<String>().eq_ignore_ascii_case("public");
                if public { out.extend(&s[name..end]) } else { push(&mut out, USER) }
                i = end;
                continue;
            }
        }
        out.push(s[i]);
        i += 1;
    }
    out
}

fn whole_word(s: &[char], name: &[char]) -> Vec<char> {
    let mut out = vec![];
    let mut i = 0;
    while i < s.len() {
        let end = i + name.len();
        let before = i.checked_sub(1).map(|b| s[b]);
        let after = s.get(end).copied();
        if starts(&s[i..], name)
            && !before.is_some_and(char::is_alphanumeric)
            && !after.is_some_and(char::is_alphanumeric)
            // Not the marks themselves, for someone called "user".
            && !(before == Some('<') && after == Some('>'))
        {
            push(&mut out, USER);
            i = end;
        } else {
            out.push(s[i]);
            i += 1;
        }
    }
    out
}

fn addresses(s: &[char]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < s.len() {
        let end = i + s[i..].iter().take_while(|&&c| c.is_alphanumeric() || c == '.' || c == ':').count();
        if end == i {
            out.push(s[i]);
            i += 1;
            continue;
        }
        out.push_str(&address(&s[i..end].iter().collect::<String>()));
        i = end;
    }
    out
}

/// `word` is letters, digits, dots and colons. A port and the punctuation after it stay.
fn address(word: &str) -> String {
    let core = word.trim_end_matches(['.', ':']);
    let tail = &word[core.len()..];
    let core = core.trim_start_matches(['.', ':']);
    let head = &word[..word.len() - tail.len() - core.len()];
    let (host, port) = core.split_once(':').map_or((core, ""), |(h, _)| (h, &core[h.len()..]));
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return if KNOWN.contains(&ip) { word.into() } else { format!("{head}{ADDRESS}{port}{tail}") };
    }
    // The colons at the ends belong to an IPv6 address, except one after it.
    [word, word.trim_end_matches('.'), word.strip_suffix(':').unwrap_or(word)]
        .into_iter()
        // Without a digit it is more likely code, as in `a::b`.
        .find(|w| w.contains(|c: char| c.is_ascii_digit()) && w.len() > 3 && w.parse::<Ipv6Addr>().is_ok())
        .map_or_else(|| word.into(), |w| format!("{ADDRESS}{}", &word[w.len()..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cleaned(line: &str) -> String {
        make(line, &["Ivan".into(), "ivan petrov".into(), "DESKTOP-7Q".into(), "ab".into()], 10_000).trim_end().to_string()
    }

    #[track_caller]
    fn check(cases: &[(&str, &str)]) {
        for (from, to) in cases {
            assert_eq!(cleaned(from), *to, "from {from}");
        }
    }

    #[test]
    fn hides_the_user() {
        check(&[
            (r"library in C:\Users\Someone\Games", r"library in C:\Users\<user>\Games"),
            (r"D:/users/Анна Каренина/roms/x.sfc", "D:/users/<user>/roms/x.sfc"),
            (r#"scan of ["C:\\Users\\J. O'Neil (work)\\roms", "E:\\Games"]: 3"#, r#"scan of ["C:\\Users\\<user>\\roms", "E:\\Games"]: 3"#),
            (r#"scan of ["C:\\USERS\\Someone"]: 3 games"#, r#"scan of ["C:\\USERS\\<user>"]: 3 games"#),
            ("library in /Users/someone/Library/Application Support/x", "library in /Users/<user>/Library/Application Support/x"),
            (r"C:\Users\Public\roms", r"C:\Users\Public\roms"),
            (r"joined C:\Users\A\1.cue -> C:\Users\A\2.cue", r"joined C:\Users\<user>\1.cue -> C:\Users\<user>\2.cue"),
            (r"E:\IVAN\roms on desktop-7q, Ivan Petrov", r"E:\<user>\roms on <user>, <user>"),
            // Parts of words and names that are too short stay.
            (r"Ivanhoe (USA) ab", r"Ivanhoe (USA) ab"),
        ]);
        assert_eq!(make(r"C:\Users\user\x user", &["user".into()], 1000), "C:\\Users\\<user>\\x <user>\r\n");
    }

    #[test]
    fn hides_addresses() {
        check(&[
            ("connected to http://192.168.1.23:8080 (device 2)", "connected to http://<address>:8080 (device 2)"),
            ("tcp connect error: 10.0.0.5:80: refused, 10.0.0.6.", "tcp connect error: <address>:80: refused, <address>."),
            ("USB http://10.42.0.1:8080 10.55.0.2 127.0.0.1:8099 http://localhost:1", "USB http://10.42.0.1:8080 10.55.0.2 127.0.0.1:8099 http://localhost:1"),
            ("http://10.42.0.10/ 10.42.0.1", "http://<address>/ 10.42.0.1"),
            ("http://my-brick.local:8080/api http://brick", "http://<address>:8080/api http://<address>"),
            ("(https://me:pw@nas.lan/x) https://nas", "(https://<address>/x) https://<address>"),
            ("https://thumbnails.libretro.com/a", "https://thumbnails.libretro.com/a"),
            ("http://[fe80::1c2:3]:8080/ at fe80::1c2:3: gone, 2001:db8::7", "http://<address>:8080/ at <address>: gone, <address>"),
            (r"\\NAS\roms\a.sfc", r"\\<address>\roms\a.sfc"),
            (r#"["\\\\my nas\\roms"]"#, r#"["\\\\<address>\\roms"]"#),
            (r"\\?\C:\roms\a.sfc", r"\\?\C:\roms\a.sfc"),
        ]);
    }

    #[test]
    fn keeps_the_rest() {
        for line in [
            "2026-12-22 23:16:22.144  ---- Retro Library 1.0.0 started, library in E:\\Games",
            "CRASH panicked at src\\hare.rs:12:5: index out of bounds",
            "std::io::Error, a::b and ::, v1.2.3.4, 1.2.3, 300.1.1.1, 1.2.3.4.5",
            "sending \"Legend of Zelda, The - Oracle (USA) [!]\" 4.5 MB/s, 12 files",
            r#"["C:\\games\\SNES", "D:\\"]"#,
        ] {
            assert_eq!(cleaned(line), line);
        }
    }

    #[test]
    fn keeps_the_newest_lines() {
        assert_eq!(make("one\r\ntwo\r\nthree\r\n", &[], 12), "two\r\nthree\r\n");
        assert_eq!(make("one\r\ntwo\r\nthree\r\n", &[], 11), "three\r\n");
        assert_eq!(make("", &[], 11), "");
    }
}
