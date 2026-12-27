//! Local time for the formats that store it, using the offset in force on each date.

/// Seconds that local time is ahead of UTC at `unix` seconds. Zero when the system cannot tell.
pub fn offset(unix: i64) -> i64 {
    // `time_t` has 32 bits on some systems and 64 on the rest.
    #[allow(irrefutable_let_patterns, clippy::useless_conversion)]
    let Ok(time) = libc::time_t::try_from(unix) else {
        return 0;
    };
    // SAFETY: `tm` is plain data, so all zeroes is a valid value of it.
    let mut local: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are valid for the call, which only writes `local`.
    #[cfg(unix)]
    let known = !unsafe { libc::localtime_r(&time, &mut local) }.is_null();
    // SAFETY: as above.
    #[cfg(windows)]
    let known = unsafe { libc::localtime_s(&mut local, &time) } == 0;
    if !known {
        return 0;
    }
    // Days from 1970 to the start of the local year, counting its leap days.
    let year = i64::from(local.tm_year) + 1900;
    let before = year - 1;
    let new_year = 365 * (year - 1970) + before.div_euclid(4) - before.div_euclid(100)
        + before.div_euclid(400)
        - 477;
    let seconds = (new_year + i64::from(local.tm_yday)) * 86_400
        + i64::from(local.tm_hour) * 3600
        + i64::from(local.tm_min) * 60
        + i64::from(local.tm_sec);
    seconds - unix
}

/// UTC seconds for a wall-clock reading, given as seconds since 1970 on the local clock.
pub fn to_utc(local: i64) -> i64 {
    // The first guess can fall on the other side of a clock change, so ask again there.
    local - offset(local - offset(local))
}
