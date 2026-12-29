use crate::process;
use quick_xml::{Reader, events::Event};
use std::{
    io,
    os::fd::AsRawFd,
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event as XEvent,
        xproto::{AtomEnum, ConnectionExt, CreateWindowAux, WindowClass},
    },
};

pub(super) const MAX_TEXT_BYTES: usize = 128 * 1024;
pub(super) const TEXT_TYPES: [(&str, Format); 6] = [
    ("text/plain;charset=utf-8", Format::Plain),
    ("UTF8_STRING", Format::Plain),
    ("text/plain", Format::Plain),
    (crate::ui::file_drop::URI_LIST, Format::Uris),
    ("text/x-moz-url", Format::Mozilla),
    ("text/html", Format::Html),
];

#[derive(Clone, Copy)]
pub(in crate::ui) enum Format {
    Plain,
    Uris,
    Mozilla,
    Html,
}

impl Format {
    pub(super) fn read(self, bytes: &[u8]) -> Option<String> {
        if let Self::Mozilla = self {
            let decoded = decode_mozilla(bytes)?;
            return decoded.lines().next().and_then(web_link);
        }
        let text = std::str::from_utf8(bytes).ok()?.trim_matches('\0');
        match self {
            Self::Plain => (!text.is_empty()).then(|| text.replace("\r\n", "\n")),
            Self::Uris => {
                let links: Vec<_> = text.lines().filter_map(web_link).collect();
                (!links.is_empty()).then(|| links.join("\n"))
            }
            Self::Html => html_link(text),
            Self::Mozilla => unreachable!(),
        }
    }
}

fn decode_mozilla(bytes: &[u8]) -> Option<String> {
    if !bytes.contains(&0) {
        return std::str::from_utf8(bytes).ok().map(str::to_owned);
    }
    let (bytes, big_endian) = if let Some(bytes) = bytes.strip_prefix(&[0xfe, 0xff]) {
        (bytes, true)
    } else {
        (bytes.strip_prefix(&[0xff, 0xfe]).unwrap_or(bytes), false)
    };
    let (pairs, tail) = bytes.as_chunks::<2>();
    if !tail.is_empty() {
        return None;
    }
    let words: Vec<_> = if big_endian {
        pairs.iter().copied().map(u16::from_be_bytes).collect()
    } else {
        pairs.iter().copied().map(u16::from_le_bytes).collect()
    };
    String::from_utf16(&words).ok()
}

fn web_link(text: &str) -> Option<String> {
    let text = text.trim_matches(|c: char| c.is_whitespace() || c == '\0');
    if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let url = url::Url::parse(text).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    Some(url.into())
}

fn html_link(html: &str) -> Option<String> {
    let mut reader = Reader::from_str(html);
    reader.config_mut().check_end_names = false;
    reader.config_mut().allow_unmatched_ends = true;
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) | Event::Empty(tag)
                if tag.name().as_ref().eq_ignore_ascii_case(b"a") =>
            {
                if let Some(url) = tag.html_attributes().flatten().find_map(|attr| {
                    if !attr.key.as_ref().eq_ignore_ascii_case(b"href") {
                        return None;
                    }
                    let raw = std::str::from_utf8(attr.value.as_ref()).ok()?;
                    let value = quick_xml::escape::unescape(raw).ok()?;
                    web_link(&value)
                }) {
                    return Some(url);
                }
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

pub(super) fn read_x11() -> io::Result<Option<String>> {
    read_x11_selection(&TEXT_TYPES, |format, bytes| format.read(bytes))
}

pub(super) fn read_x11_selection<T, F: Copy>(
    formats: &[(&str, F)],
    decode: impl Fn(F, &[u8]) -> Option<T>,
) -> io::Result<Option<T>> {
    let (connection, screen) = x11rb::connect(None).map_err(io::Error::other)?;
    let window = connection.generate_id().map_err(io::Error::other)?;
    connection
        .create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            connection.setup().roots[screen].root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new(),
        )
        .map_err(io::Error::other)?
        .check()
        .map_err(io::Error::other)?;
    let atom = |name: &str| {
        connection
            .intern_atom(false, name.as_bytes())
            .map_err(io::Error::other)?
            .reply()
            .map(|reply| reply.atom)
            .map_err(io::Error::other)
    };
    let clipboard = atom("CLIPBOARD")?;
    if connection
        .get_selection_owner(clipboard)
        .map_err(io::Error::other)?
        .reply()
        .map_err(io::Error::other)?
        .owner
        == x11rb::NONE
    {
        return Ok(None);
    }
    let property = atom("CLODAGY_PASTE_LINK")?;
    let deadline = Instant::now() + Duration::from_millis(700);
    let request = |target| -> io::Result<_> {
        connection
            .convert_selection(window, clipboard, target, property, x11rb::CURRENT_TIME)
            .map_err(io::Error::other)?;
        connection.flush().map_err(io::Error::other)?;
        loop {
            if let Some(event) = connection.poll_for_event().map_err(io::Error::other)? {
                if let XEvent::SelectionNotify(event) = event
                    && event.requestor == window
                    && event.target == target
                {
                    if event.property != property {
                        return Ok(None);
                    }
                    let reply = connection
                        .get_property(
                            true,
                            window,
                            property,
                            AtomEnum::ANY,
                            0,
                            (MAX_TEXT_BYTES / 4) as u32,
                        )
                        .map_err(io::Error::other)?
                        .reply()
                        .map_err(io::Error::other)?;
                    return Ok(Some(reply));
                }
            } else {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Ok(None);
                }
                let mut fd = [process::poll_fd(
                    connection.stream().as_raw_fd(),
                    libc::POLLIN,
                )];
                process::poll(&mut fd, remaining.as_millis().max(1) as i32)?;
            }
        }
    };
    // Some owners start an incremental transfer of the entire PNG even when
    // asked for an unsupported text format. Query the advertised types first.
    let offered = request(atom("TARGETS")?)?
        .filter(|reply| reply.type_ == u32::from(AtomEnum::ATOM))
        .and_then(|reply| reply.value32().map(|values| values.collect::<Vec<_>>()));
    for &(mime, format) in formats {
        let target = atom(mime)?;
        if offered
            .as_ref()
            .is_some_and(|types| !types.contains(&target))
        {
            continue;
        }
        if let Some(reply) = request(target)?
            && reply.format == 8
            && reply.bytes_after == 0
            && let Some(text) = decode(format, &reply.value)
        {
            return Ok(Some(text));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_hyperlinks_from_browser_clipboard_formats() {
        let url = "https://gitlab.ipeweb.tech/siagro/siagro/-/merge_requests/1636";
        let list = format!("# Copiado\r\nfile:///tmp/privado.txt\r\n{url}\r\n");
        assert_eq!(Format::Uris.read(list.as_bytes()).as_deref(), Some(url));
        let mozilla: Vec<_> = format!("{url}\nMerge request")
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(Format::Mozilla.read(&mozilla).as_deref(), Some(url));
        let html = format!("<meta charset='utf-8'><A href='{url}?a=1&amp;b=2'>MR !1636</A>");
        assert_eq!(
            Format::Html.read(html.as_bytes()),
            Some(format!("{url}?a=1&b=2"))
        );
        assert!(
            Format::Html
                .read(b"<a href='javascript:alert(1)'>teste</a>")
                .is_none()
        );
    }
}
