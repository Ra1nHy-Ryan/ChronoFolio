use std::collections::{BTreeMap, HashMap};

use chrono::{Datelike, Days, Months, NaiveDate};
use chronofolio_storage::{IndexSnapshot, Summary};
use gpui::{ScrollHandle, point, px};

pub(super) const ENTRY_BATCH: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Period {
    Anniversary,
    Week,
    Month,
    Year,
}

impl Period {
    pub fn label(self) -> &'static str {
        match self {
            Self::Anniversary => "历史上的今天",
            Self::Week => "周回顾",
            Self::Month => "月回顾",
            Self::Year => "年回顾",
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Self::Anniversary => "日",
            Self::Week => "周",
            Self::Month => "月",
            Self::Year => "年",
        }
    }
}

pub(super) struct Review {
    origin: NaiveDate,
    date: NaiveDate,
    pub period: Period,
    pub limit: usize,
    pub scroll: ScrollHandle,
    pub hovered: Option<usize>,
}

impl Review {
    pub fn new(date: NaiveDate) -> Self {
        Self {
            origin: date,
            date,
            period: Period::Anniversary,
            limit: ENTRY_BATCH,
            scroll: ScrollHandle::new(),
            hovered: None,
        }
    }

    fn reset_listing(&mut self) {
        self.limit = ENTRY_BATCH;
        self.hovered = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    pub fn select(&mut self, period: Period) {
        self.period = period;
        self.reset_listing();
    }

    pub fn at_origin(&self) -> bool {
        self.date == self.origin
    }

    pub fn reset(&mut self) {
        self.date = self.origin;
        self.reset_listing();
    }

    pub fn step(&mut self, forward: bool) {
        let next = match (self.period, forward) {
            (Period::Anniversary, true) => self.date.succ_opt(),
            (Period::Anniversary, false) => self.date.pred_opt(),
            (Period::Week, true) => self.date.checked_add_days(Days::new(7)),
            (Period::Week, false) => self.date.checked_sub_days(Days::new(7)),
            (Period::Month, true) => self.date.checked_add_months(Months::new(1)),
            (Period::Month, false) => self.date.checked_sub_months(Months::new(1)),
            (Period::Year, true) => self.date.checked_add_months(Months::new(12)),
            (Period::Year, false) => self.date.checked_sub_months(Months::new(12)),
        };
        if let Some(next) = next
            && (1..=9999).contains(&next.year())
        {
            self.date = next;
            self.reset_listing();
        }
    }

    fn bounds(&self) -> (NaiveDate, NaiveDate) {
        let date = self.date;
        match self.period {
            Period::Anniversary => (date, date),
            Period::Week => {
                let weekday = u64::from(date.weekday().num_days_from_monday());
                (
                    date.checked_sub_days(Days::new(weekday))
                        .unwrap_or(NaiveDate::MIN),
                    date.checked_add_days(Days::new(6 - weekday))
                        .unwrap_or(NaiveDate::MAX),
                )
            }
            Period::Month => {
                let start = date.with_day(1).unwrap_or(NaiveDate::MIN);
                let end = start
                    .checked_add_months(Months::new(1))
                    .and_then(|date| date.pred_opt());
                (start, end.unwrap_or(NaiveDate::MAX))
            }
            Period::Year => (
                NaiveDate::from_ymd_opt(date.year(), 1, 1).unwrap_or(NaiveDate::MIN),
                NaiveDate::from_ymd_opt(date.year(), 12, 31).unwrap_or(NaiveDate::MAX),
            ),
        }
    }

    pub fn title(&self) -> String {
        let (start, end) = self.bounds();
        match self.period {
            Period::Anniversary => format!("{}月{}日", start.month(), start.day()),
            Period::Week => format!("{} 至 {}", start.format("%Y-%m-%d"), end.format("%Y-%m-%d")),
            Period::Month => format!("{}年{}月", start.year(), start.month()),
            Period::Year => format!("{}年", start.year()),
        }
    }

    pub fn data<'a>(&self, index: &'a IndexSnapshot) -> Recap<'a> {
        let (start, end) = self.bounds();
        let matches = |date: NaiveDate| {
            if self.period == Period::Anniversary {
                date.year() < start.year()
                    && date.month() == start.month()
                    && date.day() == start.day()
            } else {
                (start..=end).contains(&date)
            }
        };

        let mut recap = Recap::default();
        let mut by_day = BTreeMap::<NaiveDate, Totals>::new();
        let mut tags = HashMap::<&str, usize>::new();
        for entry in index.summaries.iter().filter(|entry| matches(entry.date)) {
            by_day.entry(entry.date).or_default().entries += 1;
            recap.entries.push(entry);
            for tag in &entry.classification.tags {
                *tags.entry(tag).or_default() += 1;
            }
        }
        for day in index.days.iter().filter(|day| matches(day.date)) {
            if day.properties.is_some() {
                by_day.entry(day.date).or_default();
            }
            if let Some(mood) = day.mood.filter(|mood| (1..=5).contains(mood)) {
                let totals = by_day.entry(day.date).or_default();
                totals.rated_days = 1;
                totals.mood_total = usize::from(mood);
            }
        }
        for task in index.tasks.iter().filter(|task| matches(task.date)) {
            recap.tasks += 1;
            recap.completed_tasks += usize::from(task.task.done);
        }
        recap.active_days = by_day.len();
        recap.rated_days = by_day.values().map(|day| day.rated_days).sum();
        let mood_total = by_day.values().map(|day| day.mood_total).sum();
        recap.mood = mean(mood_total, recap.rated_days);
        recap.tags = tags.into_iter().collect();
        recap
            .tags
            .sort_unstable_by(|(a, ac), (b, bc)| bc.cmp(ac).then_with(|| a.cmp(b)));

        let mut buckets = BTreeMap::<NaiveDate, Bucket>::new();
        if self.period != Period::Anniversary {
            for date in start.iter_days().take_while(|&date| date <= end) {
                let (key, label) = self.bucket(start, date);
                buckets.entry(key).or_insert_with(|| Bucket::new(label));
            }
        }
        for (date, totals) in by_day {
            let (key, label) = self.bucket(start, date);
            let bucket = buckets.entry(key).or_insert_with(|| Bucket::new(label));
            bucket.date = Some(date);
            bucket.totals.entries += totals.entries;
            bucket.totals.rated_days += totals.rated_days;
            bucket.totals.mood_total += totals.mood_total;
        }
        if self.period == Period::Anniversary {
            // Display the most recent comparable years and keep all entries in the list.
            recap.buckets = buckets.into_values().rev().take(10).collect();
            recap.buckets.reverse();
        } else {
            recap.buckets = buckets.into_values().collect();
        }
        recap
    }

    fn bucket(&self, start: NaiveDate, date: NaiveDate) -> (NaiveDate, String) {
        match self.period {
            Period::Anniversary => (date, format!("{}年", date.year())),
            Period::Week => (date, format!("{}/{}", date.month(), date.day())),
            Period::Month => {
                let first = (date.day() - 1) / 7 * 7 + 1;
                let last = (first + 6).min(self.bounds().1.day());
                let key = start.with_day(first).unwrap_or(date);
                (
                    key,
                    if first == last {
                        format!("{first}日")
                    } else {
                        format!("{first}–{last}日")
                    },
                )
            }
            Period::Year => (
                date.with_day(1).unwrap_or(date),
                format!("{}月", date.month()),
            ),
        }
    }
}

#[derive(Default)]
pub(super) struct Recap<'a> {
    pub entries: Vec<&'a Summary>,
    pub active_days: usize,
    pub rated_days: usize,
    pub mood: Option<f32>,
    pub tasks: usize,
    pub completed_tasks: usize,
    pub tags: Vec<(&'a str, usize)>,
    pub buckets: Vec<Bucket>,
}

#[derive(Default)]
struct Totals {
    entries: usize,
    rated_days: usize,
    mood_total: usize,
}

pub(super) struct Bucket {
    pub label: String,
    pub date: Option<NaiveDate>,
    totals: Totals,
}

impl Bucket {
    fn new(label: String) -> Self {
        Self {
            label,
            date: None,
            totals: Totals::default(),
        }
    }

    pub fn entries(&self) -> usize {
        self.totals.entries
    }

    pub fn mood(&self) -> Option<f32> {
        mean(self.totals.mood_total, self.totals.rated_days)
    }
}

fn mean(sum: usize, count: usize) -> Option<f32> {
    (count > 0).then(|| sum as f32 / count as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chronofolio_storage::IndexedDay;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[test]
    fn week_month_and_year_follow_calendar_boundaries() {
        let mut review = Review::new(date(2025, 1, 1));
        review.select(Period::Week);
        assert_eq!(review.bounds(), (date(2024, 12, 30), date(2025, 1, 5)));
        review.step(false);
        assert_eq!(review.bounds(), (date(2024, 12, 23), date(2024, 12, 29)));
        review.select(Period::Year);
        assert_eq!(review.bounds(), (date(2024, 1, 1), date(2024, 12, 31)));
        review.reset();
        assert_eq!(review.bounds(), (date(2025, 1, 1), date(2025, 12, 31)));
        let mut leap = Review::new(date(2024, 1, 31));
        leap.select(Period::Month);
        leap.step(true);
        assert_eq!(leap.bounds(), (date(2024, 2, 1), date(2024, 2, 29)));
        assert_eq!(
            leap.data(&IndexSnapshot::default())
                .buckets
                .last()
                .unwrap()
                .label,
            "29日"
        );
    }

    #[test]
    fn counts_property_only_dates_once_without_imputing_mood() {
        let mut review = Review::new(date(2026, 12, 14));
        review.select(Period::Month);
        let index = IndexSnapshot {
            days: vec![
                IndexedDay {
                    date: date(2026, 12, 5),
                    mood: None,
                    properties: Some("steps = 0".into()),
                },
                IndexedDay {
                    date: date(2026, 12, 6),
                    mood: Some(5),
                    properties: Some("walked = false".into()),
                },
            ],
            ..IndexSnapshot::default()
        };
        let recap = review.data(&index);
        assert_eq!(recap.active_days, 2);
        assert_eq!(recap.mood, Some(5.));
    }

    #[test]
    fn leap_anniversary_counts_mood_only_days_and_skips_unrated_days() {
        let review = Review::new(date(2024, 2, 29));
        let index = IndexSnapshot {
            days: [
                (date(2024, 2, 29), Some(5)),
                (date(2020, 2, 29), Some(4)),
                (date(2016, 2, 29), Some(2)),
                (date(2012, 2, 29), None),
                (date(2019, 2, 28), Some(1)),
            ]
            .into_iter()
            .map(|(date, mood)| IndexedDay {
                date,
                mood,
                properties: None,
            })
            .collect(),
            ..IndexSnapshot::default()
        };
        let recap = review.data(&index);
        assert!(recap.entries.is_empty());
        assert_eq!(recap.active_days, 2);
        assert_eq!(recap.rated_days, 2);
        assert_eq!(recap.mood, Some(3.));
        assert_eq!(
            recap.buckets.iter().map(Bucket::mood).collect::<Vec<_>>(),
            [Some(2.), Some(4.)]
        );
    }
}
