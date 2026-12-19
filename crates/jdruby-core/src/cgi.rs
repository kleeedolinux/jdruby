//! CGI::EscapeExt, loaded by the standard library's cgi/escape.rb.
use crate::string::{compat_error, enc_from_value, enc_info, enc_object, enc_valid, transcode};
use jdruby_runtime::*;

fn escape(th: &mut Thread, value: Value, form: bool) -> R {
    let string = expect_str(th, value)?;
    let input = str_bytes(string);
    let mut out = Vec::with_capacity(input.len());
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in input.iter() {
        match b {
            b' ' if form => out.push(b'+'),
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b),
            _ => out.extend_from_slice(&[b'%', HEX[(b >> 4) as usize], HEX[(b & 15) as usize]]),
        }
    }
    Ok(str_from_vec(out, str_enc(string)))
}

fn unescape(th: &mut Thread, args: &[Value], form: bool) -> R {
    check_args(th, args, 1, 2)?;
    let string = expect_str(th, args[0])?;
    // The form decoder translates '+' to space before processing escapes.
    // Its character selectors are UTF-8 strings (String#tr).
    if form && !str_bytes(string).is_empty() && !enc_info(str_enc(string)).ascii {
        return Err(compat_error(th, str_enc(string), ENC_UTF8));
    }
    let input = str_bytes(string);
    let mut out = Vec::with_capacity(input.len());
    let mut pos = 0;
    while pos < input.len() {
        let b = input[pos];
        pos += 1;
        if b == b'%' && pos + 1 < input.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hex(input[pos]), hex(input[pos + 1])) {
                out.push((hi * 16 + lo) as u8);
                pos += 2;
                continue;
            }
        }
        out.push(if b == b'+' && form { b' ' } else { b });
    }
    let encoding = args.get(1).copied().or_else(|| {
        let cgi = const_get_own(vm().c.object, intern("CGI"))?;
        if !is_class_or_module(cgi) {
            return None;
        }
        cvar_lookup(cgi, intern("@@accept_charset")).map(|(_, value)| value)
    }).unwrap_or_else(|| enc_object(ENC_UTF8));
    let enc = enc_from_value(th, encoding)?;
    let enc = if enc_valid(&out, enc) { enc } else { str_enc(string) };
    Ok(str_from_vec(out, enc))
}

fn escape_html(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for &b in bytes {
        match b {
            b'&' => out.extend_from_slice(b"&amp;"),
            b'<' => out.extend_from_slice(b"&lt;"),
            b'>' => out.extend_from_slice(b"&gt;"),
            b'"' => out.extend_from_slice(b"&quot;"),
            b'\'' => out.extend_from_slice(b"&#39;"),
            _ => out.push(b),
        }
    }
    out
}

/// The input starts just after '&'. Return the code point and the number
/// of bytes to consume, including the mandatory semicolon.
fn html_reference(bytes: &[u8], limit: u32) -> Option<(u32, usize)> {
    if bytes.first() != Some(&b'#') {
        for (name, code) in [(b"amp;".as_slice(), b'&'), (b"apos;", b'\''), (b"quot;", b'"'), (b"lt;", b'<'), (b"gt;", b'>')] {
            if bytes.starts_with(name) {
                return Some((code as u32, name.len()));
            }
        }
        return None;
    }
    let (radix, start) = if matches!(bytes.get(1), Some(b'x' | b'X')) { (16, 2) } else { (10, 1) };
    let mut code: u32 = 0;
    for (i, &b) in bytes.iter().enumerate().skip(start) {
        if b == b';' && i != start {
            return Some((code, i + 1));
        }
        code = code * radix + (b as char).to_digit(radix)?;
        if code >= limit {
            return None;
        }
    }
    None
}

fn unescape_html(bytes: &[u8], enc: u64) -> Vec<u8> {
    let limit = match enc {
        ENC_UTF8 => 0x10ffff,
        _ if enc_info(enc).name == "ISO-8859-1" => 256,
        _ => 128,
    };
    let mut out = Vec::with_capacity(bytes.len());
    let mut pos = 0;
    while pos < bytes.len() {
        let b = bytes[pos];
        pos += 1;
        if b == b'&' {
            if let Some((cp, n)) = html_reference(&bytes[pos..], limit) {
                pos += n;
                if limit <= 256 || cp <= 0x7f {
                    out.push(cp as u8);
                } else if let Some(ch) = char::from_u32(cp) {
                    out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                } else {
                    // Like pack("U"), CGI accepts surrogate code points here.
                    out.extend_from_slice(&[0xed, 0x80 | ((cp >> 6) & 63) as u8, 0x80 | (cp & 63) as u8]);
                }
                continue;
            }
        }
        out.push(b);
    }
    out
}

fn html(th: &mut Thread, value: Value, escape: bool) -> R {
    let string = expect_str(th, value)?;
    let enc = str_enc(string);
    let convert = |bytes: &[u8], charset| if escape { escape_html(bytes) } else { unescape_html(bytes, charset) };
    let out = if enc_info(enc).ascii {
        convert(str_bytes(string), enc)
    } else {
        let bytes = transcode(th, str_bytes(string), enc, ENC_UTF8, None)?;
        transcode(th, &convert(&bytes, ENC_UTF8), ENC_UTF8, enc, None)?
    };
    Ok(str_from_vec(out, enc))
}

pub fn init() {
    vm().builtin_features.insert("cgi/escape.so".into(), |th| {
        let cgi = define_class("CGI", vm().c.object);
        if !is_class(cgi) {
            return Err(th.type_error("CGI is not a class"));
        }
        let escape_mod = define_module_under(cgi, "Escape");
        let ext = define_module_under(cgi, "EscapeExt");
        if !is_module(escape_mod) || !is_module(ext) {
            return Err(th.type_error("CGI escape extensions must be modules"));
        }
        def(ext, "escape", 1, |th, _, args, _| escape(th, args[0], true));
        def(ext, "escapeURIComponent", 1, |th, _, args, _| escape(th, args[0], false));
        def(ext, "unescape", -1, |th, _, args, _| unescape(th, args, true));
        def(ext, "unescapeURIComponent", -1, |th, _, args, _| unescape(th, args, false));
        def(ext, "escapeHTML", 1, |th, _, args, _| html(th, args[0], true));
        def(ext, "unescapeHTML", 1, |th, _, args, _| html(th, args[0], false));
        def_alias(ext, "escape_uri_component", "escapeURIComponent");
        def_alias(ext, "unescape_uri_component", "unescapeURIComponent");
        prepend_module(th, escape_mod, ext)
    });
}
