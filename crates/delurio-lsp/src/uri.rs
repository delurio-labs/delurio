//! A file's `file:` URI and its path. An editor percent-encodes a path's bytes that are not URI characters, as a
//! Turkish or Japanese name's are (`d%C3%BCzenle`, `%E6%97%A5%E6%9C%AC%E8%AA%9E`), and may write the same path
//! otherwise (a capital hex digit, an encoded `/`, a drive's colon); the server keys a file by its path, and answers
//! with the URI the editor sent for it where it has one.

/// the path a `file:` URI names, absolute and normal; None for another scheme, a host other than none or `localhost`,
/// or an encoding that is not UTF-8
pub fn path_of(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://").or_else(|| uri.strip_prefix("FILE://"))?;
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (host, path) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "/"),
    };
    if !(host.is_empty() || host.eq_ignore_ascii_case("localhost")) {
        return None;
    }
    let decoded = decode(path)?;
    // `/D:/shop`: on Windows the slash is the URI's own, before the drive
    let decoded = match decoded.strip_prefix('/') {
        Some(from_drive) if cfg!(windows) && from_drive.as_bytes().get(1) == Some(&b':') => from_drive,
        _ => &decoded,
    };
    Some(delurio_lang::workspace::key(decoded))
}

/// the `file:` URI of an absolute path, its bytes encoded but for the unreserved ones and `/`, as VS Code writes it
pub fn uri_of(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 8);
    out.push_str("file://");
    let path = delurio_core::nodepath::slashed(path);
    if !path.starts_with('/') {
        // a drive
        out.push('/');
    }
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_in_every_script_goes_there_and_back() {
        let path = "/home/ş/graphs/düzenle-日本語/İş akışı.yaml";
        let uri = uri_of(path);
        assert_eq!(
            uri,
            "file:///home/%C5%9F/graphs/d%C3%BCzenle-%E6%97%A5%E6%9C%AC%E8%AA%9E/%C4%B0%C5%9F%20ak%C4%B1%C5%9F%C4%B1.yaml"
        );
        assert_eq!(path_of(&uri).as_deref(), Some(path));
        // written otherwise by an editor: small hex digits, an encoded slash, a host of localhost
        assert_eq!(
            path_of("file://localhost/home/d%c3%bczenle%2Fflow.yaml").as_deref(),
            Some("/home/düzenle/flow.yaml")
        );
        assert_eq!(path_of("file:///g/a/../b/flow.yaml").as_deref(), Some("/g/b/flow.yaml"));
        assert_eq!(path_of("untitled:Untitled-1"), None);
        assert_eq!(path_of("file://server/share/x"), None);
        assert_eq!(path_of("file:///g/%FF"), None);
        assert_eq!(path_of("file:///g/%E"), None);
    }
}
