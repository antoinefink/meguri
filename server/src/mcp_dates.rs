// SPDX-License-Identifier: MIT
//! M5's bounded timestamp grammar, shared by both input boundaries.
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SearchOrder { #[default] OldestFirst, NewestFirst }
impl SearchOrder {
    pub(crate) fn sql(self) -> &'static str {
        match self { Self::OldestFirst => "ASC", Self::NewestFirst => "DESC" }
    }
    pub(crate) fn beyond(self, id: i64, position: i64) -> bool {
        match self { Self::OldestFirst => id > position, Self::NewestFirst => id < position }
    }
}

/// Returns whole seconds and nanoseconds. No permissive RFC parser or optional
/// dependency feature is needed. Check the byte grammar before indexing.
pub(crate) fn timestamp(value: &str) -> Option<(i64, u32)> {
    let b = value.as_bytes();
    if !(20..=64).contains(&b.len()) || !value.is_ascii()
        || b[4]!=b'-' || b[7]!=b'-' || b[10]!=b'T' || b[13]!=b':' || b[16]!=b':' { return None; }
    fn number(b: &[u8]) -> Option<u32> {
        b.iter().try_fold(0, |n, d| d.is_ascii_digit().then(||n*10+u32::from(d-b'0')))
    }
    let year = number(&b[..4])? as i32;
    if year == 0 { return None; }
    let month = time::Month::try_from(number(&b[5..7])? as u8).ok()?;
    let date = time::Date::from_calendar_date(year,month,number(&b[8..10])? as u8).ok()?;
    let (hour,minute,second) = (number(&b[11..13])?,number(&b[14..16])?,number(&b[17..19])?);
    if hour>23 || minute>59 || second>59 { return None; }
    let mut end = 19;
    let mut nanos = 0;
    if b[end]==b'.' {
        end += 1;
        let start = end;
        while end<b.len() && b[end].is_ascii_digit() { end += 1; }
        let digits = end-start;
        if !(1..=9).contains(&digits) { return None; }
        nanos = number(&b[start..end])? * 10u32.pow(9-digits as u32);
    }
    let offset = match b.get(end..)? {
        [b'Z'] => 0,
        [sign @ (b'+' | b'-'), h1,h2,b':',m1,m2] => {
            let h = number(&[*h1,*h2])?;
            let m = number(&[*m1,*m2])?;
            if h>23 || m>59 { return None; }
            (h*3600+m*60) as i64 * if *sign==b'+' {1} else {-1}
        }
        _ => return None,
    };
    let seconds = date.midnight().assume_utc().unix_timestamp()
        + i64::from(hour*3600+minute*60+second)-offset;
    (0..=253_402_300_799).contains(&seconds).then_some((seconds,nanos))
}

pub(crate) fn bounds(since: Option<&str>, before: Option<&str>, millis: bool) -> Option<(Option<i64>,Option<i64>)> {
    let whole = |text| timestamp(text).map(|(seconds,fraction)| if millis {seconds*1000+i64::from(fraction/1_000_000)} else {seconds});
    let since = match since {Some(text)=>Some(whole(text)?),None=>None};
    let before = match before {Some(text)=>Some(whole(text)?),None=>None};
    if since.zip(before).is_some_and(|(s,b)|s>=b) { return None; }
    Some((since,before))
}
pub(crate) fn display(value: i64, millis: bool) -> Option<String> {
    if value<0 { return None; }
    let seconds = if millis {value/1000} else {value};
    if seconds>253_402_300_799 { return None; }
    let t = time::OffsetDateTime::from_unix_timestamp(seconds).ok()?;
    let base = format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",t.year(),u8::from(t.month()),t.day(),t.hour(),t.minute(),t.second());
    Some(if millis {format!("{base}.{:03}Z",value%1000)} else {format!("{base}Z")})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timestamp_grammar_and_instant_limits() {
        for (text,expected) in [
            ("1970-01-01T00:00:00Z",(0,0)),
            ("1969-12-31T23:00:00-01:00",(0,0)),
            ("1970-01-01T23:59:00+23:59",(0,0)),
            ("1970-01-01T00:00:00.1-00:00",(0,100_000_000)),
            ("1970-01-01T00:00:00.123456789Z",(0,123_456_789)),
            ("9999-12-31T23:59:59.999999999Z",(253_402_300_799,999_999_999)),
            ("2000-02-29T00:00:00Z",(951_782_400,0)),
        ] { assert_eq!(timestamp(text),Some(expected),"{text}"); }
        for text in ["", "2026-12-14", "2026-12-14T00:00Z", "2026-12-14t00:00:00Z", "2026-12-14T00:00:00z",
            "2026-12-14T00:00:00", "2026-12-14T00:00:60Z", "2026-12-14T24:00:00Z", "2026-12-14T00:60:00Z",
            "2026-12-14T00:00:00.Z", "2026-12-14T00:00:00.1234567890Z", "2026-12-14T00:00:00+24:00",
            "2026-12-14T00:00:00+00:60", "2026-12-14T00:00:00+0100", "2026-12-14T00:00:00Z ",
            "1900-02-29T00:00:00Z", "2026-02-30T00:00:00Z", "0000-01-01T00:00:00Z", "10000-01-01T00:00:00Z",
            "1969-12-31T23:59:59.999999999Z", "1970-01-01T00:00:00+00:01", "9999-12-31T23:59:59-00:01",
            "２０２６-12-14T00:00:00Z"] { assert_eq!(timestamp(text),None,"{text}"); }
        for digits in 1..=9 {
            let fraction="1".repeat(digits);
            let expected=fraction.parse::<u32>().unwrap()*10u32.pow(9-digits as u32);
            assert_eq!(timestamp(&format!("1970-01-01T00:00:00.{fraction}Z")),Some((0,expected)));
        }
        assert_eq!(timestamp(&format!("1970-01-01T00:00:00.{}Z","1".repeat(64))),None);
        assert_eq!(bounds(Some("1970-01-01T00:00:01.123999999Z"),None,true),Some((Some(1123),None)));
        assert_eq!(bounds(Some("1970-01-01T00:00:01.123999999Z"),None,false),Some((Some(1),None)));
        for millis in [false,true] {
            assert_eq!(bounds(Some("1970-01-01T00:00:01Z"),Some("1970-01-01T00:00:01.000000001Z"),millis),None);
            assert_eq!(bounds(Some("1970-01-01T00:00:02Z"),Some("1970-01-01T00:00:01Z"),millis),None);
        }
    }
}
