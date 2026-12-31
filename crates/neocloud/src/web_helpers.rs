//! What `@neocloud/url`, `@neocloud/uuid` and `@neocloud/unicode` call: what web apps need for texts and addresses. They reach nothing but random bytes.
//!
//! All texts are UTF-8. Any other argument is an error in the script. The limit of a VM does not count what a Rust function holds, so
//! each function that takes a text has a limit of its own.

use icu_casemap::CaseMapper;
use luau_vm::{Module, Named, Offer, TextError};
use unicode_segmentation::UnicodeSegmentation;
use url::Url;
use uuid::Builder;

use crate::library::module;

/// `parse(text)` gives a table with `href`, `username`, `host`, `password`, `query` and `fragment`, or `nil`.
pub const URL: Module = module(c"@neocloud-host/url", || vec![Offer::new(c"parse", parse)]);

/// `v4()` gives a new random UUID, in lower case and with hyphens.
pub const UUID: Module = module(c"@neocloud-host/uuid", || vec![Offer::new(c"v4", v4)]);

/// `fold(text)`, `graphemes(text)` and `grapheme_count(text)`.
pub const UNICODE: Module = module(c"@neocloud-host/unicode", || {
    vec![
        Offer::new(c"fold", fold),
        Offer::new(c"graphemes", graphemes),
        Offer::new(c"grapheme_count", grapheme_count),
    ]
});

/// In bytes. Far more than any server takes.
const LONGEST_URL: usize = 64 << 10;
/// In bytes, for the functions of `@neocloud/unicode`: as many as a request can have. What `fold` gives can be three times as long.
const LONGEST_TEXT: usize = 8 << 20;
/// Each is a text of its own, which can take far more memory than its bytes. One alone can be as long as the whole text.
const MOST_GRAPHEMES: usize = 512 << 10;

/// Nested, because only pairs are values.
type Parts = (
    (String, String),
    (
        (Option<String>, Option<String>),
        (Option<String>, Option<String>),
    ),
);

/// The parts of an absolute URL, by the rules of browsers. `nil` for any other text, and for one that is too long.
///
/// `href` is the whole URL, normalized. The rest is as in there, so it is still percent-encoded. What is not there is `nil`, but `username` is then empty.
/// An empty query or fragment is there: `wss://host/?` has the query `""`.
fn parse(text: &str) -> Option<Named<Parts>> {
    if text.len() > LONGEST_URL {
        return None;
    }
    let url = Url::parse(text).ok()?;
    let optional = [url.host_str(), url.password(), url.query(), url.fragment()];
    let [host, password, query, fragment] = optional.map(|text| text.map(str::to_owned));
    let username = url.username().to_owned();
    let href = String::from(url);
    Some(Named {
        names: &[
            c"href",
            c"username",
            c"host",
            c"password",
            c"query",
            c"fragment",
        ],
        values: ((href, username), ((host, password), (query, fragment))),
    })
}

fn v4() -> Result<String, TextError> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes)
        .map_err(|error| TextError(format!("the system has no random bytes: {error}")))?;
    Ok(Builder::from_random_bytes(bytes).into_uuid().to_string())
}

fn check_length(function: &str, text: &str) -> Result<(), TextError> {
    if text.len() > LONGEST_TEXT {
        let problem = format!("{function} takes at most {LONGEST_TEXT} bytes");
        return Err(TextError(problem));
    }
    Ok(())
}

/// For comparing texts without regard to case, by the full case folding of Unicode, which is the same for every language. It does not
/// normalize: an `é` of one code point stays different from one of two.
fn fold(text: &str) -> Result<String, TextError> {
    check_length("fold", text)?;
    Ok(CaseMapper::new().fold_string(text).into_owned())
}

/// What people see as single characters, in order. Together they are the whole text.
fn graphemes(text: &str) -> Result<Vec<String>, TextError> {
    check_length("graphemes", text)?;
    // Counted first, so that a text with too many takes no memory.
    if text.graphemes(true).nth(MOST_GRAPHEMES).is_some() {
        let problem = format!("graphemes takes a text with at most {MOST_GRAPHEMES} of them");
        return Err(TextError(problem));
    }
    Ok(text.graphemes(true).map(str::to_owned).collect())
}

/// How many there are, also if they are too many for [`graphemes`].
fn grapheme_count(text: &str) -> Result<f64, TextError> {
    check_length("grapheme_count", text)?;
    Ok(text.graphemes(true).count() as f64)
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashSet,
        io,
        path::{Path, PathBuf},
    };

    use luau_vm::{Everything, Files, Vm};
    use uuid::{Uuid, Variant, Version};

    use super::*;

    struct NoFiles;

    impl Files for NoFiles {
        fn locate(&self, name: &Path) -> Option<PathBuf> {
            Some(name.into())
        }

        fn name(&self, file: &Path) -> PathBuf {
            file.into()
        }

        fn real_path(&self, _: &Path) -> Option<PathBuf> {
            None
        }

        fn is_directory(&self, _: &Path) -> bool {
            false
        }

        fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
            Err(io::ErrorKind::NotFound.into())
        }

        fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
            None
        }
    }

    /// Runs a script that has the three modules under their names.
    fn run(script: &str) {
        const MODULES: &[Module] = &[URL, UUID, UNICODE];
        let mut vm = Vm::new().unwrap();
        vm.add_require(NoFiles, MODULES, Everything).unwrap();
        let script = format!(
            "local url = require('@neocloud-host/url')
            local uuid = require('@neocloud-host/uuid')
            local unicode = require('@neocloud-host/unicode')
            {script}"
        );
        if let Err(error) = vm.run(c"@test", script.as_bytes()) {
            panic!("{error}");
        }
    }

    #[test]
    fn a_plain_address_has_only_a_host_and_a_normalized_href() {
        run("
            local info = url.parse('WSS://Agents.Example.test:443/a/../acp')
            assert(info.href == 'wss://agents.example.test/acp')
            assert(info.host == 'agents.example.test')
            assert(info.username == '')
            assert(info.password == nil and info.query == nil and info.fragment == nil)
            assert(url.parse('ws://[::1]:9000').host == '[::1]')
            assert(url.parse('ws://[::1]:9000').href == 'ws://[::1]:9000/')
            assert(url.parse('wss://bücher.test').host == 'xn--bcher-kva.test')
        ");
    }

    #[test]
    fn what_chats_refuses_in_an_address_is_there() {
        run("
            local info = url.parse('wss://ann:p%20w@host.test/acp?key=1#top')
            assert(info.username == 'ann' and info.password == 'p%20w')
            assert(info.query == 'key=1' and info.fragment == 'top')
            assert(info.host == 'host.test')
            assert(url.parse('wss://:secret@host.test').password == 'secret')
            -- Empty is not the same as absent.
            local empty = url.parse('wss://host.test/?#')
            assert(empty.query == '' and empty.fragment == '')
        ");
    }

    #[test]
    fn what_is_no_address_gives_nil() {
        run("
            for _, text in { '', 'pears', '/acp', 'wss://', 'wss://a b', 'wss://host:99999', 'ws://[::1' } do
                assert(url.parse(text) == nil, text)
            end
            assert(url.parse('mailto:ann@host.test').host == nil)
        ");
    }

    #[test]
    fn a_url_has_a_longest_length() {
        let start = "wss://host.test/";
        let longest = format!("{start}{}", "a".repeat(LONGEST_URL - start.len()));
        assert!(parse(&longest).is_some());
        assert!(parse(&format!("{longest}a")).is_none());
    }

    #[test]
    fn a_uuid_is_random_and_says_so() {
        let mut seen = HashSet::new();
        for _ in 0..1000 {
            let text = v4().unwrap_or_else(|error| panic!("{}", error.0));
            let uuid = Uuid::parse_str(&text).unwrap();
            assert_eq!(uuid.get_version(), Some(Version::Random));
            assert_eq!(uuid.get_variant(), Variant::RFC4122);
            assert_eq!(text, uuid.hyphenated().to_string());
            assert!(seen.insert(text));
        }
        run("
            local id = uuid.v4()
            assert(#id == 36 and id:match('^%x+%-%x+%-4%x+%-[89ab]%x+%-%x+$'))
            assert(id ~= uuid.v4())
        ");
    }

    #[test]
    fn folding_ignores_case_beyond_ascii() {
        run("
            assert(unicode.fold('') == '')
            assert(unicode.fold('PEARS Ünd') == 'pears ünd')
            assert(unicode.fold('Straße') == unicode.fold('STRASSE'))
            assert(unicode.fold('ΟΔΟΣ') == unicode.fold('οδος'))
            assert(unicode.fold('ΟΔΟς') == unicode.fold('οδοσ'))
            -- Not normalized.
            assert(unicode.fold('\\u{c9}') == '\\u{e9}')
            assert(unicode.fold('E\\u{301}') == 'e\\u{301}')
        ");
    }

    #[test]
    fn graphemes_are_what_people_see() {
        run("
            local family = '👨\\u{200d}👩\\u{200d}👧'
            local text = 'e\\u{301}' .. family .. '🇬🇧🇫🇷' .. '\\r\\n' .. 'a'
            local parts = unicode.graphemes(text)
            assert(#parts == 6 and unicode.grapheme_count(text) == 6)
            assert(parts[1] == 'e\\u{301}' and parts[2] == family)
            assert(parts[3] == '🇬🇧' and parts[4] == '🇫🇷' and parts[5] == '\\r\\n')
            assert(table.concat(parts) == text)
            assert(table.concat(parts, '', 1, 2) == 'e\\u{301}' .. family)
            assert(#unicode.graphemes('') == 0 and unicode.grapheme_count('') == 0)
        ");
    }

    #[test]
    fn bytes_that_are_no_text_are_an_error() {
        run("
            for _, call in { url.parse, unicode.fold, unicode.graphemes, unicode.grapheme_count } do
                assert(not pcall(call, '\\xff'))
                assert(not pcall(call, nil))
            end
        ");
    }

    /// The addresses in the tests of Chats and Assistants, and what Chats stores in place of others.
    #[test]
    fn chats_stores_the_normalized_address() {
        run("
            for _, text in {
                'ws://build.example.com:5424/acp',
                'wss://review.example.com/acp',
                'wss://orchid.example/acp',
                'wss://agents.example.test/acp',
            } do
                assert(url.parse(text).href == text, text)
            end
            for text, href in {
                ['wss://orchid.example'] = 'wss://orchid.example/',
                ['ws://orchid.example:80/acp'] = 'ws://orchid.example/acp',
                ['wss://orchid.example:80/acp'] = 'wss://orchid.example:80/acp',
                ['wss://orchid.example/./a/%2e%2e/acp'] = 'wss://orchid.example/acp',
                ['wss://orchid.example/my acp'] = 'wss://orchid.example/my%20acp',
                ['wss://orchid.example/é'] = 'wss://orchid.example/%C3%A9',
                ['ws://127.1/acp'] = 'ws://127.0.0.1/acp',
            } do
                assert(url.parse(text).href == href, text)
            end
            -- It checks the length of both, because the second can be longer.
            local endpoint = 'wss://orchid.example/' .. string.rep('é', 1000)
            assert(unicode.grapheme_count(endpoint) == 1021)
            assert(unicode.grapheme_count(url.parse(endpoint).href) == 6021)
        ");
    }

    /// Notes, Todos, Projects, Skills, Chats and Notebooks have limits in characters.
    #[test]
    fn an_emoji_is_one_character_at_the_limits_of_apps() {
        run("
            for _, one in {
                '🍐', '❤\\u{fe0f}', '👍🏽', '1\\u{fe0f}\\u{20e3}', '🇬🇧',
                '👨\\u{200d}👩\\u{200d}👧\\u{200d}👦', '🏳\\u{fe0f}\\u{200d}🌈', 'e\\u{301}', '\\u{e9}',
            } do
                assert(unicode.grapheme_count(one) == 1, one)
                for _, limit in { 60, 120, 500, 2000 } do
                    assert(unicode.grapheme_count(string.rep(one, limit)) == limit, one)
                end
                -- As Notebooks shortens a text.
                local parts = unicode.graphemes(string.rep(one, 161))
                assert(#parts == 161, one)
                assert(table.concat(parts, '', 1, 160) == string.rep(one, 160), one)
            end
        ");
    }

    /// Notebooks folds titles, tags and what it searches, and Skills folds tags.
    #[test]
    fn titles_tags_and_searches_match_in_any_case() {
        run("
            local function finds(text, query)
                return unicode.fold(text):find(unicode.fold(query), 1, true) ~= nil
            end
            assert(finds('Dinner at the CAFÉ 🍐', 'café 🍐'))
            assert(finds('Große Straße', 'STRASSE'))
            assert(finds('ПРИВЕТ, мир', 'привет'))
            assert(not finds('Dinner at the café', 'cafe'))
            for text, folded in {
                ['ÀÉÎÕÜ'] = 'àéîõü',
                ['ΑΒΓ'] = 'αβγ',
                ['#Ideas-2026'] = '#ideas-2026',
                ['👩\\u{200d}💻 日本語'] = '👩\\u{200d}💻 日本語',
                -- The same for every language, also for Turkish.
                ['I'] = 'i',
                ['\\u{130}'] = 'i\\u{307}',
            } do
                assert(unicode.fold(text) == folded, text)
                assert(unicode.fold(folded) == folded, text)
            end
        ");
    }

    fn problem<T>(result: Result<T, TextError>) -> String {
        result.err().unwrap().0
    }

    #[test]
    fn a_text_has_a_longest_length() {
        let longest = "A".repeat(LONGEST_TEXT);
        assert!(fold(&longest).is_ok_and(|text| text.len() == LONGEST_TEXT));
        assert!(grapheme_count(&longest).is_ok_and(|count| count == LONGEST_TEXT as f64));

        let longer = longest + "A";
        for (function, problem) in [
            ("fold", problem(fold(&longer))),
            ("graphemes", problem(graphemes(&longer))),
            ("grapheme_count", problem(grapheme_count(&longer))),
        ] {
            assert_eq!(
                problem,
                format!("{function} takes at most {LONGEST_TEXT} bytes")
            );
        }
    }

    /// The limit for the number of graphemes says nothing about the memory for a few long ones.
    #[test]
    fn a_single_grapheme_has_a_longest_length() {
        // Each of these characters has two bytes.
        let longest = format!("\u{e9}{}", "\u{301}".repeat(LONGEST_TEXT / 2 - 1));
        assert_eq!(longest.len(), LONGEST_TEXT);
        assert!(grapheme_count(&longest).is_ok_and(|count| count == 1.0));
        assert!(graphemes(&longest).is_ok_and(|parts| parts == [longest.as_str()]));

        let longer = longest + "\u{301}";
        assert!(grapheme_count(&longer).is_err());
        assert!(graphemes(&longer).is_err());
    }

    #[test]
    fn graphemes_gives_a_limited_number() {
        let most = "a".repeat(MOST_GRAPHEMES);
        assert!(graphemes(&most).is_ok_and(|parts| parts.len() == MOST_GRAPHEMES));
        let more = most + "a";
        let expected = format!("graphemes takes a text with at most {MOST_GRAPHEMES} of them");
        assert_eq!(problem(graphemes(&more)), expected);
        assert!(grapheme_count(&more).is_ok_and(|count| count == (MOST_GRAPHEMES + 1) as f64));
    }
}
