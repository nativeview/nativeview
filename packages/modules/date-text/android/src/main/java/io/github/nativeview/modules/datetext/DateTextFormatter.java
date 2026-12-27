package io.github.nativeview.modules.datetext;

import java.util.Calendar;
import java.util.GregorianCalendar;
import java.util.TimeZone;

/**
 * Pure-JVM, zero-regex calendar, timezone, natural relative timestamp, and localized hover
 * tooltip formatter shared by {@link DateTextModel}, {@link DateTextCanvasPainter},
 * {@link NvDateTextView}, and Jetpack Compose.
 */
final class DateTextFormatter {
    private static final String[] EN_MONTHS = {
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"
    };
    private static final String[] DE_MONTHS = {
        "Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.", "Nov.", "Dez."
    };
    private static final String[] FR_MONTHS = {
        "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."
    };
    private static final String[] ES_MONTHS = {
        "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"
    };
    private static final String[] AR_MONTHS = {
        "يناير", "فبراير", "مارس", "أبريل", "مايو", "يونيو",
        "يوليو", "أغسطس", "سبتمبر", "أكتوبر", "نوفمبر", "ديسمبر"
    };
    private static final String[] HE_MONTHS = {
        "ינו׳", "פבר׳", "מרץ", "אפר׳", "מאי", "יוני",
        "יולי", "אוג׳", "ספט׳", "אוק׳", "נוב׳", "דצמ׳"
    };

    private DateTextFormatter() {}

    /** Extracts lowercase ASCII primary language tag without regex allocation (safe on `"-"` / `""`). */
    static String primaryLang(String locale) {
        if (locale == null) return "en";
        int start = 0;
        final int len = locale.length();
        while (start < len && locale.charAt(start) <= ' ') start++;
        int end = start;
        while (end < len) {
            final char c = locale.charAt(end);
            if (c == '-' || c == '_' || c <= ' ') break;
            end++;
        }
        if (end <= start) return "en";
        final StringBuilder sb = new StringBuilder(end - start);
        for (int i = start; i < end; i++) {
            final char c = locale.charAt(i);
            sb.append(c >= 'A' && c <= 'Z' ? (char) (c + 32) : c);
        }
        return sb.toString();
    }

    static boolean isUtcTimeZone(String tz) {
        if (tz == null) return true;
        final String s = tz.trim();
        return s.isEmpty()
                || "UTC".equalsIgnoreCase(s)
                || "Z".equalsIgnoreCase(s)
                || "Etc/UTC".equalsIgnoreCase(s)
                || "GMT".equalsIgnoreCase(s)
                || "Etc/GMT".equalsIgnoreCase(s);
    }

    private static TimeZone resolveTimeZoneObject(String tz) {
        if (isUtcTimeZone(tz)) return TimeZone.getTimeZone("UTC");
        final String s = tz.trim();
        if ("local".equalsIgnoreCase(s) || "system".equalsIgnoreCase(s)) {
            return TimeZone.getDefault();
        }
        if (s.startsWith("+") || s.startsWith("-")) {
            return TimeZone.getTimeZone("GMT" + s);
        }
        final TimeZone cand = TimeZone.getTimeZone(s);
        if ("GMT".equals(cand.getID()) && !"GMT".equalsIgnoreCase(s)) {
            return TimeZone.getTimeZone("UTC");
        }
        return cand;
    }

    static int resolveOffsetSeconds(String tz, long epochS) {
        if (isUtcTimeZone(tz)) return 0;
        final TimeZone resolved = resolveTimeZoneObject(tz);
        try {
            return resolved.getOffset(Math.multiplyExact(epochS, 1000L)) / 1000;
        } catch (ArithmeticException ex) {
            return resolved.getRawOffset() / 1000;
        }
    }

    static long satAdd(long a, int b) {
        if (b > 0 && a > Long.MAX_VALUE - b) return Long.MAX_VALUE;
        if (b < 0 && a < Long.MIN_VALUE - b) return Long.MIN_VALUE;
        return a + b;
    }

    /** Single shared Howard Hinnant civil-from-days UTC decomposition: `{year, month, day, hour, minute, second}`. */
    static long[] utcComponents(long epochS) {
        final long days = Math.floorDiv(epochS, 86_400L);
        final int secsOfDay = (int) Math.floorMod(epochS, 86_400L);
        final long z = days + 719_468L;
        final long era = Math.floorDiv(z, 146_097L);
        final long doe = z - era * 146_097L;
        final long yoe = (doe - doe / 1_460L + doe / 36_524L - doe / 146_096L) / 365L;
        final long y = yoe + era * 400L;
        final long doy = doe - (365L * yoe + yoe / 4L - yoe / 100L);
        final long mp = (5L * doy + 2L) / 153L;
        final int day = (int) (doy - (153L * mp + 2L) / 5L + 1L);
        final int month = (int) (mp < 10L ? mp + 3L : mp - 9L);
        final long year = y + (month <= 2 ? 1L : 0L);
        return new long[] {year, month, day, secsOfDay / 3_600, (secsOfDay % 3_600) / 60, secsOfDay % 60};
    }

    static void writeUtcDate(long epochS, StringBuilder out) {
        final long[] c = utcComponents(epochS);
        appendYear(c[0], out);
        out.append('-');
        appendTwoDigits((int) c[1], out);
        out.append('-');
        appendTwoDigits((int) c[2], out);
    }

    static void writeNaturalRelative(
            long targetEpochS, long nowEpochS, String timeZone, String locale, StringBuilder out) {
        final long absU = absDiffUnsigned(targetEpochS, nowEpochS);
        final boolean future = targetEpochS > nowEpochS;
        final String lang = primaryLang(locale);
        if (Long.compareUnsigned(absU, 60L) < 0) {
            switch (lang) {
                case "de": out.append("gerade eben"); break;
                case "fr": out.append("à l’instant"); break;
                case "es": out.append("ahora mismo"); break;
                case "ja": out.append("たった今"); break;
                case "zh": out.append("刚刚"); break;
                case "ko": out.append("방금"); break;
                case "ar": out.append("الآن"); break;
                case "he":
                case "iw": out.append("ממש עכשיו"); break;
                default: out.append("just now"); break;
            }
            return;
        }
        if (Long.compareUnsigned(absU, 3_600L) < 0) {
            appendNaturalUnit(lang, Long.divideUnsigned(absU, 60L), future, false, out);
            return;
        }
        final long tLocal = satAdd(targetEpochS, resolveOffsetSeconds(timeZone, targetEpochS));
        final long nLocal = satAdd(nowEpochS, resolveOffsetSeconds(timeZone, nowEpochS));
        final long dayDiff = Math.floorDiv(tLocal, 86_400L) - Math.floorDiv(nLocal, 86_400L);
        if (dayDiff == 0L) {
            appendNaturalUnit(lang, Long.divideUnsigned(absU, 3_600L), future, true, out);
        } else if (dayDiff == -1L) {
            switch (lang) {
                case "de": out.append("gestern"); break;
                case "fr": out.append("hier"); break;
                case "es": out.append("ayer"); break;
                case "ja": out.append("昨日"); break;
                case "zh": out.append("昨天"); break;
                case "ko": out.append("어제"); break;
                case "ar": out.append("أمس"); break;
                case "he":
                case "iw": out.append("אתמול"); break;
                default: out.append("yesterday"); break;
            }
        } else if (dayDiff == 1L) {
            switch (lang) {
                case "de": out.append("morgen"); break;
                case "fr": out.append("demain"); break;
                case "es": out.append("mañana"); break;
                case "ja": out.append("明日"); break;
                case "zh": out.append("明天"); break;
                case "ko": out.append("내일"); break;
                case "ar": out.append("غدًا"); break;
                case "he":
                case "iw": out.append("מחר"); break;
                default: out.append("tomorrow"); break;
            }
        } else {
            final long[] tc = utcComponents(tLocal);
            final long[] nc = utcComponents(nLocal);
            appendCalendarDate(lang, tc[0], (int) tc[1], (int) tc[2], tc[0] != nc[0], out);
        }
    }

    static String formatTooltip(long epochS, String timeZone, String locale) {
        final String lang = primaryLang(locale);
        final long[] u = utcComponents(epochS);
        final StringBuilder out = new StringBuilder(64);
        if (isUtcTimeZone(timeZone)) {
            appendCalendarDate(lang, u[0], (int) u[1], (int) u[2], true, out);
            out.append(", ");
            appendTwoDigits((int) u[3], out);
            out.append(':');
            appendTwoDigits((int) u[4], out);
            out.append(':');
            appendTwoDigits((int) u[5], out);
            out.append(" UTC");
            return out.toString();
        }
        final int offS = resolveOffsetSeconds(timeZone, epochS);
        final long[] l = utcComponents(satAdd(epochS, offS));
        appendCalendarDate(lang, l[0], (int) l[1], (int) l[2], true, out);
        out.append(", ");
        appendTwoDigits((int) l[3], out);
        out.append(':');
        appendTwoDigits((int) l[4], out);
        out.append(':');
        appendTwoDigits((int) l[5], out);
        out.append(' ');
        appendIsoOffset(offS, out);
        out.append(" (");
        appendYear(u[0], out);
        out.append('-');
        appendTwoDigits((int) u[1], out);
        out.append('-');
        appendTwoDigits((int) u[2], out);
        out.append(' ');
        appendTwoDigits((int) u[3], out);
        out.append(':');
        appendTwoDigits((int) u[4], out);
        out.append(':');
        appendTwoDigits((int) u[5], out);
        out.append(" UTC)");
        return out.toString();
    }

    private static long localMidnightEpochS(TimeZone tz, int year, int month1Based, int day) {
        final GregorianCalendar cal = new GregorianCalendar(tz);
        cal.clear();
        cal.set(year, month1Based - 1, day, 0, 0, 0);
        return Math.floorDiv(cal.getTimeInMillis(), 1000L);
    }

    private static long nextLocalMidnightEpochS(TimeZone tz, long nowS) {
        try {
            final GregorianCalendar cal = new GregorianCalendar(tz);
            cal.setTimeInMillis(Math.multiplyExact(nowS, 1000L));
            cal.set(Calendar.HOUR_OF_DAY, 0);
            cal.set(Calendar.MINUTE, 0);
            cal.set(Calendar.SECOND, 0);
            cal.set(Calendar.MILLISECOND, 0);
            cal.add(Calendar.DAY_OF_MONTH, 1);
            return Math.floorDiv(cal.getTimeInMillis(), 1000L);
        } catch (ArithmeticException ex) {
            return nowS + 86_400L;
        }
    }

    /** Returns exact DST-aware adaptive delay in ms until next visible boundary, or `-1L` when static/idle. */
    static long nextChangeDelayMs(
            long startEpochS, long targetEpochS, DateTextModel.Mode mode,
            DateTextModel.RelativeStyle relStyle, String timeZone, String fallback, long nowWallMs) {
        if (!DateTextModel.isTimeVarying(startEpochS, targetEpochS, mode, fallback)) return -1L;
        final long nowS = Math.floorDiv(nowWallMs, 1000L);
        final long subMs = Math.floorMod(nowWallMs, 1000L);
        if (mode == DateTextModel.Mode.BOUNDED_COUNTDOWN && nowS >= targetEpochS) return -1L;
        if (mode == DateTextModel.Mode.RELATIVE && relStyle == DateTextModel.RelativeStyle.NATURAL) {
            final long absU = absDiffUnsigned(targetEpochS, nowS);
            if (Long.compareUnsigned(absU, 60L) < 0) {
                final long secs = targetEpochS >= nowS ? (absU + 60L) : Math.max(1L, 60L - absU);
                return Math.max(16L, secs * 1000L - subMs);
            }
            if (Long.compareUnsigned(absU, 3_600L) < 0) {
                final long rem = Long.remainderUnsigned(absU, 60L);
                final long secs = targetEpochS > nowS ? (rem + 1L) : (60L - rem);
                return Math.max(16L, secs * 1000L - subMs);
            }
            final TimeZone tzObj = resolveTimeZoneObject(timeZone);
            final long tLocal = satAdd(targetEpochS, resolveOffsetSeconds(timeZone, targetEpochS));
            final long nLocal = satAdd(nowS, resolveOffsetSeconds(timeZone, nowS));
            final long dayDiff = Math.floorDiv(tLocal, 86_400L) - Math.floorDiv(nLocal, 86_400L);
            final long toMidnightS = Math.max(1L, nextLocalMidnightEpochS(tzObj, nowS) - nowS);
            if (dayDiff == 0L) {
                final long rem = Long.remainderUnsigned(absU, 3_600L);
                final long hourStepS = targetEpochS > nowS ? (rem + 1L) : (3_600L - rem);
                return Math.max(16L, Math.min(hourStepS, toMidnightS) * 1000L - subMs);
            }
            if (dayDiff == -1L) return Math.max(16L, toMidnightS * 1000L - subMs);
            if (dayDiff == 1L) {
                final long intoMinsS = Math.max(1L, absU - 3_599L);
                return Math.max(16L, Math.min(toMidnightS, intoMinsS) * 1000L - subMs);
            }
            final long[] tc = utcComponents(tLocal);
            final long[] nc = utcComponents(nLocal);
            if (dayDiff < -1L && tc[0] != nc[0]) return -1L;
            final long toNewYearS = Math.max(1L, localMidnightEpochS(tzObj, (int) (nc[0] + 1L), 1, 1) - nowS);
            if (dayDiff < -1L) {
                return Math.max(16L, Math.min(toNewYearS, 86_400L) * 1000L - subMs);
            }
            final GregorianCalendar tomCal = new GregorianCalendar(tzObj);
            tomCal.clear();
            tomCal.set((int) tc[0], (int) tc[1] - 1, (int) tc[2], 0, 0, 0);
            tomCal.add(Calendar.DAY_OF_MONTH, -1);
            final long toTomorrowS = Math.max(1L, Math.floorDiv(tomCal.getTimeInMillis(), 1000L) - nowS);
            final long secs = (tc[0] != nc[0] && toNewYearS < toTomorrowS) ? toNewYearS : toTomorrowS;
            return Math.max(16L, Math.min(secs, 86_400L) * 1000L - subMs);
        }
        return Math.max(16L, 1000L - subMs);
    }

    static long absDiffUnsigned(long a, long b) {
        final long ua = a ^ Long.MIN_VALUE;
        final long ub = b ^ Long.MIN_VALUE;
        return a >= b ? (ua - ub) : (ub - ua);
    }

    static long positiveDiffUnsigned(long a, long b) {
        return a <= b ? 0L : (a ^ Long.MIN_VALUE) - (b ^ Long.MIN_VALUE);
    }

    static void writeHmsUnsigned(long totalSecsU, StringBuilder out) {
        final long hours = Long.divideUnsigned(totalSecsU, 3_600L);
        final int rem = (int) Long.remainderUnsigned(totalSecsU, 3_600L);
        final int mins = rem / 60;
        final int secs = rem % 60;
        if (hours > 0L) {
            out.append(hours).append(':');
            appendTwoDigits(mins, out);
            out.append(':');
            appendTwoDigits(secs, out);
        } else {
            out.append(mins).append(':');
            appendTwoDigits(secs, out);
        }
    }

    static void writeCompactDurationUnsigned(long totalSecsU, StringBuilder out) {
        if (totalSecsU == 0L) {
            out.append("0s");
        } else if (Long.compareUnsigned(totalSecsU, 60L) < 0) {
            out.append((int) totalSecsU).append('s');
        } else if (Long.compareUnsigned(totalSecsU, 3_600L) < 0) {
            final int total = (int) totalSecsU;
            out.append(total / 60).append('m');
            if (total % 60 > 0) out.append(' ').append(total % 60).append('s');
        } else if (Long.compareUnsigned(totalSecsU, 86_400L) < 0) {
            final int total = (int) totalSecsU;
            out.append(total / 3_600).append('h');
            if ((total % 3_600) / 60 > 0) out.append(' ').append((total % 3_600) / 60).append('m');
        } else {
            final long days = Long.divideUnsigned(totalSecsU, 86_400L);
            final int hours = (int) Long.remainderUnsigned(totalSecsU, 86_400L) / 3_600;
            out.append(days).append('d');
            if (hours > 0) out.append(' ').append(hours).append('h');
        }
    }

    static void appendTwoDigits(int v, StringBuilder out) {
        if (v < 10) out.append('0');
        out.append(v);
    }

    static void appendYear(long year, StringBuilder out) {
        final long abs = year < 0 ? -year : year;
        if (year < 0) out.append('-');
        if (abs < 10) out.append("000");
        else if (abs < 100) out.append("00");
        else if (abs < 1000) out.append('0');
        out.append(abs);
    }

    private static void appendIsoOffset(int offS, StringBuilder out) {
        out.append(offS < 0 ? '-' : '+');
        final long mag = Math.abs((long) offS);
        appendTwoDigits((int) (mag / 3600L), out);
        out.append(':');
        appendTwoDigits((int) ((mag % 3600L) / 60L), out);
    }

    private static void appendNaturalUnit(String lang, long count, boolean future, boolean isHour, StringBuilder out) {
        switch (lang) {
            case "de":
                out.append(future ? "in " : "vor ").append(count).append(isHour ? " Std." : " Min.");
                break;
            case "fr":
                out.append(future ? "dans " : "il y a ").append(count).append(isHour ? " h" : " min");
                break;
            case "es":
                out.append(future ? "en " : "hace ").append(count).append(isHour ? " h" : " min");
                break;
            case "ja":
                out.append(count).append(isHour ? "時間" : "分").append(future ? "後" : "前");
                break;
            case "zh":
                out.append(count).append(isHour ? "小时" : "分钟").append(future ? "后" : "前");
                break;
            case "ko":
                out.append(count).append(isHour ? "시간" : "분").append(future ? " 후" : " 전");
                break;
            case "ar": {
                out.append(future ? "خلال " : "منذ ");
                final long n100 = count % 100L;
                if (count == 1L) out.append(isHour ? "ساعة" : "دقيقة");
                else if (count == 2L) out.append(isHour ? "ساعتين" : "دقيقتين");
                else if (n100 >= 3L && n100 <= 10L) out.append(count).append(isHour ? " ساعات" : " دقائق");
                else out.append(count).append(isHour ? " ساعة" : " دقيقة");
                break;
            }
            case "he":
            case "iw":
                out.append(future ? "בעוד " : "לפני ");
                if (count == 1L) out.append(isHour ? "שעה" : "דקה");
                else if (isHour && count == 2L) out.append("שעתיים");
                else out.append(count).append(isHour ? " שע׳" : " דק׳");
                break;
            default:
                if (future) out.append("in ").append(count).append(isHour ? 'h' : 'm');
                else out.append(count).append(isHour ? "h ago" : "m ago");
                break;
        }
    }

    private static void appendCalendarDate(
            String lang, long year, int month, int day, boolean includeYear, StringBuilder out) {
        final int mi = Math.max(0, Math.min(11, month - 1));
        if ("ja".equals(lang) || "zh".equals(lang)) {
            if (includeYear) out.append(year).append('年');
            out.append(month).append('月').append(day).append('日');
        } else if ("ko".equals(lang)) {
            if (includeYear) out.append(year).append("년 ");
            out.append(month).append("월 ").append(day).append('일');
        } else if ("de".equals(lang)) {
            out.append(day).append(". ").append(DE_MONTHS[mi]);
            if (includeYear) out.append(' ').append(year);
        } else if ("fr".equals(lang)) {
            out.append(day).append(' ').append(FR_MONTHS[mi]);
            if (includeYear) out.append(' ').append(year);
        } else if ("es".equals(lang)) {
            out.append(day).append(' ').append(ES_MONTHS[mi]);
            if (includeYear) out.append(' ').append(year);
        } else if ("ar".equals(lang)) {
            out.append(day).append(' ').append(AR_MONTHS[mi]);
            if (includeYear) out.append(' ').append(year);
        } else if ("he".equals(lang) || "iw".equals(lang)) {
            out.append(day).append(" ב").append(HE_MONTHS[mi]);
            if (includeYear) out.append(' ').append(year);
        } else {
            out.append(EN_MONTHS[mi]).append(' ').append(day);
            if (includeYear) {
                out.append(", ");
                appendYear(year, out);
            }
        }
    }
}
