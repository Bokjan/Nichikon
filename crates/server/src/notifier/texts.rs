//! What users read.
//!
//! A message can arrive hours late, and is often seen only on a lock screen. So the first line says what has
//! changed and not how it is, the second one begins with the home and the time, and both are still true a day
//! later. Neither gives a cause, because the server does not know it, nor advice. What to do is on the page to
//! which it leads. An end speaks only of the one thing that is over.
//!
//! The words are those of the pages. `tests/notices.json` keeps them from drifting apart.

use jiff::{Timestamp, civil::Weekday, tz::TimeZone};

use super::Kind;

/// What the text is about.
#[derive(Debug, Clone, Copy)]
pub(super) struct Facts {
    pub kind: Kind,
    pub is_end: bool,
    /// Since when it is the case, or when it was seen to be over.
    pub event_at: Timestamp,
    pub code: Option<i32>,
    pub decided_at: Timestamp,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Text {
    pub title: String,
    pub body: String,
}

impl Text {
    pub fn new(facts: &Facts, home: &str, zone: &TimeZone) -> Self {
        let code = match facts.code {
            Some(code) if !facts.is_end => format!("（コード{code}）"),
            _ => String::new(),
        };
        let title = title(facts.kind, facts.is_end);
        Self {
            title: format!("{title}{code}"),
            body: format!("「{home}」：{}", when(facts, zone)),
        }
    }
}

fn title(kind: Kind, is_end: bool) -> &'static str {
    match (kind, is_end) {
        (Kind::Fault, false) => "機器に異常が発生しました",
        // The device shows only one at a time, and does not say that it was put right.
        (Kind::Fault, true) => "機器の異常報告がなくなりました",
        (Kind::Islanded, false) => "自立運転に切り替わりました",
        (Kind::Islanded, true) => "自立運転が終わりました",
        (Kind::CollectorOffline, false) => "コレクターと通信できなくなりました",
        (Kind::CollectorOffline, true) => "コレクターと通信できるようになりました",
        (Kind::DeviceNotFound, false) => "蓄電システムが応答しなくなりました",
        (Kind::DeviceNotFound, true) => "蓄電システムが応答するようになりました",
    }
}

fn when(facts: &Facts, zone: &TimeZone) -> String {
    let at = moment(facts.event_at, zone);
    let state = match (facts.kind, facts.is_end) {
        (Kind::Fault | Kind::Islanded, _) => return format!("{at}の測定で確認しました。"),
        // Says what was seen, or it would read as if somebody had taken note of it.
        (Kind::CollectorOffline, true) => return format!("{at}に通信を確認しました。"),
        (Kind::DeviceNotFound, true) => return format!("{at}に応答を確認しました。"),
        (Kind::CollectorOffline, false) => "通信できず",
        (Kind::DeviceNotFound, false) => "応答がなく",
    };
    // Up to when it is known. How it went on cannot be said here.
    let is_same_day = [facts.event_at, facts.decided_at]
        .map(|ts| zone.to_datetime(ts).date())
        .windows(2)
        .all(|days| days[0] == days[1]);
    let until = match is_same_day {
        true => minute(facts.decided_at, zone),
        false => moment(facts.decided_at, zone),
    };
    format!("{at}から{state}、{until}の時点でも同じ状態でした。")
}

/// 「12月27日（日） 15:20」, as `formatDay` and `formatMinute` of the pages write it.
fn moment(ts: Timestamp, zone: &TimeZone) -> String {
    let date = zone.to_datetime(ts).date();
    let weekday = match date.weekday() {
        Weekday::Sunday => '日',
        Weekday::Monday => '月',
        Weekday::Tuesday => '火',
        Weekday::Wednesday => '水',
        Weekday::Thursday => '木',
        Weekday::Friday => '金',
        Weekday::Saturday => '土',
    };
    let (month, day) = (date.month(), date.day());
    format!("{month}月{day}日（{weekday}） {}", minute(ts, zone))
}

fn minute(ts: Timestamp, zone: &TimeZone) -> String {
    let time = zone.to_datetime(ts);
    format!("{}:{:02}", time.hour(), time.minute())
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::{accounts::MAX_NAME_CHARS, push::MAX_TEXT_BYTES};

    fn tokyo() -> TimeZone {
        TimeZone::get("Asia/Tokyo").unwrap()
    }

    /// Begun at 15:02, and told ten minutes later.
    fn facts(kind: Kind, is_end: bool) -> Facts {
        Facts {
            kind,
            is_end,
            event_at: "2026-12-27T06:02:30Z".parse().unwrap(),
            code: (kind == Kind::Fault && !is_end).then_some(101),
            decided_at: "2026-12-27T06:12:35Z".parse().unwrap(),
        }
    }

    #[test]
    fn the_texts() {
        let texts = Kind::ALL.map(|kind| {
            [false, true].map(|is_end| {
                let text = Text::new(&facts(kind, is_end), "自宅", &tokyo());
                (text.title, text.body)
            })
        });
        let texts: Vec<_> = texts
            .iter()
            .flatten()
            .map(|(a, b)| [a.as_str(), b])
            .collect();
        assert_eq!(
            texts,
            [
                [
                    "機器に異常が発生しました（コード101）",
                    "「自宅」：12月27日（日） 15:02の測定で確認しました。",
                ],
                [
                    "機器の異常報告がなくなりました",
                    "「自宅」：12月27日（日） 15:02の測定で確認しました。",
                ],
                [
                    "自立運転に切り替わりました",
                    "「自宅」：12月27日（日） 15:02の測定で確認しました。",
                ],
                [
                    "自立運転が終わりました",
                    "「自宅」：12月27日（日） 15:02の測定で確認しました。",
                ],
                [
                    "コレクターと通信できなくなりました",
                    "「自宅」：12月27日（日） 15:02から通信できず、15:12の時点でも同じ状態でした。",
                ],
                [
                    "コレクターと通信できるようになりました",
                    "「自宅」：12月27日（日） 15:02に通信を確認しました。",
                ],
                [
                    "蓄電システムが応答しなくなりました",
                    "「自宅」：12月27日（日） 15:02から応答がなく、15:12の時点でも同じ状態でした。",
                ],
                [
                    "蓄電システムが応答するようになりました",
                    "「自宅」：12月27日（日） 15:02に応答を確認しました。",
                ],
            ]
        );
    }

    #[test]
    fn a_fault_without_a_code_has_none() {
        let facts = Facts {
            code: None,
            ..facts(Kind::Fault, false)
        };
        let text = Text::new(&facts, "自宅", &tokyo());
        assert_eq!(text.title, "機器に異常が発生しました");
    }

    #[test]
    fn a_second_time_on_another_day_has_its_date() {
        let facts = Facts {
            event_at: "2026-12-27T14:55:00Z".parse().unwrap(),
            decided_at: "2026-12-27T15:05:00Z".parse().unwrap(),
            ..facts(Kind::CollectorOffline, false)
        };
        let body = |zone: &TimeZone| Text::new(&facts, "自宅", zone).body;
        assert_eq!(
            body(&tokyo()),
            "「自宅」：12月27日（日） 23:55から通信できず、12月28日（月） 0:05の時点でも同じ状態でした。"
        );
        assert_eq!(
            body(&TimeZone::UTC),
            "「自宅」：12月27日（日） 14:55から通信できず、15:05の時点でも同じ状態でした。"
        );
    }

    /// `web/src/notices/words.test.ts` compares the pages with the same file.
    #[test]
    fn the_words_are_those_of_the_pages() {
        let same: Value = serde_json::from_str(include_str!("../../tests/notices.json")).unwrap();
        for kind in Kind::ALL {
            let beginning = same["beginnings"][kind.column()].as_str().unwrap();
            assert!(title(kind, false).starts_with(beginning), "{beginning}");
            // What of the device is over is the message about a fault, and not the fault itself.
            if kind != Kind::Fault {
                let end = title(kind, true);
                let subject = beginning.trim_end_matches('し');
                assert!(end.starts_with(subject), "{end}");
            }
        }
        let code = same["code"]["text"].as_str().unwrap();
        assert_eq!(same["code"]["code"], 101);
        let text = Text::new(&facts(Kind::Fault, false), "自宅", &tokyo());
        assert!(text.title.ends_with(code), "{}", text.title);
        for example in same["moments"].as_array().unwrap() {
            let of = |name: &str| example[name].as_str().unwrap();
            let zone = TimeZone::get(of("zone")).unwrap();
            assert_eq!(moment(of("time").parse().unwrap(), &zone), of("text"));
        }
    }

    #[test]
    fn the_longest_texts_fit_into_a_message() {
        // Four bytes each, and those that JSON writes with two.
        for character in ["\u{20bb7}", "\"", "\\"] {
            let home = character.repeat(MAX_NAME_CHARS);
            for kind in Kind::ALL {
                for is_end in [false, true] {
                    let facts = Facts {
                        code: Some(65_535),
                        event_at: "2026-12-10T14:55:00Z".parse().unwrap(),
                        ..facts(kind, is_end)
                    };
                    let text = Text::new(&facts, &home, &tokyo());
                    let notification = crate::push::Notification {
                        title: &text.title,
                        body: &text.body,
                        navigate: &format!("{}/sites/{}/notices", "x".repeat(300), i64::MAX),
                        tag: &kind.tag(crate::SiteId(i64::MAX)),
                    };
                    let length = notification.to_text().len();
                    assert!(length <= MAX_TEXT_BYTES, "{length} bytes");
                }
            }
        }
    }
}
