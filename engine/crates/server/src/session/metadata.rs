//! `media.metadata`: what the EXIF of the file of a still of the project says, read from the file
//! as it is asked for (`clavilux_media::photo::metadata_of_file`), for the File tab of the Photo
//! page: when the photograph was taken, with what, how its EXIF turns it, and where, kept apart.
//! The thumbnail that the EXIF holds is not sent. Nothing of the project changes.

use std::sync::Arc;

use clavilux_media::photo::{self, Gps, Metadata, Taken};
use serde::{Deserialize, Serialize};
use serde_json::json;
use serde_json::value::RawValue;

use super::{cannot_read, Connection, Engine, Reply};
use crate::rpc::{self, Fault};

/// The params of `media.metadata`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Asked {
    id: String,
}

/// When it was taken, as the answer says it.
#[derive(Debug, PartialEq, Serialize)]
struct When {
    /// The date and the time of day of the camera's clock, with the fraction of the second, as
    /// RFC 3339 writes it without an offset: `2026-11-18T21:30:05.25`.
    date: String,
    /// How far that clock was ahead of UTC, in minutes, where the EXIF says it.
    offset: Option<i16>,
    /// The second of UTC since 1970 that it was, where the offset is known: a time of the camera's
    /// own zone alone names no moment.
    utc: Option<i64>,
}

/// Where it was taken, as the answer says it.
#[derive(Debug, PartialEq, Serialize)]
struct Place {
    latitude: f64,
    longitude: f64,
    altitude: Option<f64>,
}

/// The answer to `media.metadata`: each is `null` where the EXIF does not say it, or there is no
/// EXIF (`exif` false).
#[derive(Debug, PartialEq, Serialize)]
struct Answer {
    id: String,
    exif: bool,
    /// The orientation that the EXIF says, 1 to 8. How the media is shown is its facts' rotation
    /// and mirror: of HEIF and AVIF their `irot` and `imir` count, not this.
    orientation: Option<u16>,
    taken: Option<When>,
    make: Option<String>,
    model: Option<String>,
    lens: Option<String>,
    iso: Option<u32>,
    /// Seconds, as a fraction: `[1, 250]` is 1/250 s.
    exposure: Option<[u32; 2]>,
    /// The f-number.
    aperture: Option<f64>,
    /// Millimetres.
    focal_length: Option<f64>,
    /// Apart from the rest, as the EXIF keeps it: it may be left out of what is shown or shared.
    gps: Option<Place>,
}

/// `media.metadata`: see the module's doc and `PROTOCOL.md`.
pub(super) async fn media_metadata(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked: Asked = rpc::params("media.metadata", r#"{"id": "m1"}"#, params)?;
    let path = {
        let state = engine.state.lock().await;
        let media = state
            .history
            .project()
            .media
            .iter()
            .find(|media| media.id == asked.id)
            .ok_or_else(|| {
                Fault::params(format!("there is no media {} in the project", asked.id))
                    .with_data(json!({"reason": "missing", "media": asked.id}))
            })?;
        if !media.facts.video.as_ref().is_some_and(|video| video.still) {
            return Err(Fault::params(format!("media {} is not a still", asked.id))
                .with_data(json!({"reason": "not_still", "media": asked.id}))
                .into());
        }
        media.path.clone()
    };
    // The file is read with the state let go, as many at once as files are read for an import.
    let permit = Arc::clone(&engine.reading)
        .acquire_owned()
        .await
        .expect("the semaphore is never closed");
    let file = path.clone();
    let read = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        photo::metadata_of_file(std::path::Path::new(&file))
    })
    .await
    .map_err(|error| {
        Fault::new(
            rpc::CANNOT_READ,
            format!("the engine failed to read it: {error}"),
        )
    })?
    .map_err(|error| cannot_read(&path, error.reason(), &error.to_string()))?;
    let answer = answer(asked.id, read);
    Ok(match connection.queue(rpc::result_line(id, &answer)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// The answer of media `id` whose file's EXIF says `read`, or that has none.
fn answer(id: String, read: Option<Metadata>) -> Answer {
    let exif = read.is_some();
    let read = read.unwrap_or_default();
    Answer {
        id,
        exif,
        orientation: read.orientation.map(photo::Orientation::exif),
        taken: read.taken.map(when),
        make: read.make,
        model: read.model,
        lens: read.lens,
        iso: read.iso,
        exposure: read.exposure,
        aperture: read.aperture,
        focal_length: read.focal_length,
        gps: read.gps.map(|gps: Gps| Place {
            latitude: gps.latitude,
            longitude: gps.longitude,
            altitude: gps.altitude,
        }),
    }
}

/// When it was taken, as the answer says it.
fn when(taken: Taken) -> When {
    let utc = taken.offset.map(|offset| {
        let days = days_from_civil(
            i64::from(taken.year),
            i64::from(taken.month),
            i64::from(taken.day),
        );
        days * 86_400
            + i64::from(taken.hour) * 3_600
            + i64::from(taken.minute) * 60
            + i64::from(taken.second)
            - i64::from(offset) * 60
    });
    When {
        date: Taken {
            offset: None,
            ..taken
        }
        .rfc3339(),
        offset: taken.offset,
        utc,
    }
}

/// The days from 1970-01-01 to a date of the proleptic Gregorian calendar (Howard Hinnant's
/// `days_from_civil`), before it below 0.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let shifted = if month > 2 { month - 3 } else { month + 9 };
    let of_year = (153 * shifted + 2) / 5 + day - 1;
    let of_era_days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    era * 146_097 + of_era_days - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_counted_from_1970_either_way() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(1969, 12, 31), -1);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        assert_eq!(days_from_civil(2026, 11, 18), 20_775);
        assert_eq!(days_from_civil(1, 1, 1), -719_162);
    }

    #[test]
    fn a_time_with_its_offset_names_a_second_of_utc_and_one_without_names_none() {
        let taken = Taken {
            year: 2026,
            month: 11,
            day: 18,
            hour: 21,
            minute: 30,
            second: 5,
            nanosecond: Some(250_000_000),
            offset: Some(480),
        };
        assert_eq!(
            when(taken),
            When {
                date: "2026-11-18T21:30:05.25".into(),
                offset: Some(480),
                // 13:30:05 UTC of 2026-11-18.
                utc: Some(20_775 * 86_400 + 13 * 3_600 + 30 * 60 + 5),
            }
        );
        let local = Taken {
            offset: None,
            nanosecond: None,
            ..taken
        };
        assert_eq!(
            when(local),
            When {
                date: "2026-11-18T21:30:05".into(),
                offset: None,
                utc: None,
            }
        );
    }

    #[test]
    fn a_file_without_exif_answers_that_it_has_none_and_no_thumbnail_is_sent() {
        let none = answer("m1".into(), None);
        assert!(!none.exif);
        assert_eq!(none.orientation, None);
        assert_eq!(none.taken, None);
        let read = Metadata {
            orientation: photo::Orientation::from_exif(6),
            make: Some("Clavilux Optics".into()),
            thumbnail: Some(vec![0xff, 0xd8]),
            ..Metadata::default()
        };
        let some = serde_json::to_value(answer("m2".into(), Some(read))).unwrap();
        assert_eq!(some["exif"], true);
        assert_eq!(some["orientation"], 6);
        assert_eq!(some["make"], "Clavilux Optics");
        assert_eq!(some["gps"], serde_json::Value::Null);
        assert!(some.get("thumbnail").is_none());
    }
}
