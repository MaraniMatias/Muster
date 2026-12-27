//! A delimited text file read as a table.
//!
//! A `.csv` file is a table that happens to be written one record per line, and
//! a window that draws it as text draws a table badly: a record of forty fields
//! becomes a wall of wrapped text in which no column lines up with the one
//! above it. This module is the reading of such a file as what it is — the
//! records and the fields they hold — and the comparison of two readings, so a
//! change set can say which cells changed rather than which lines did.
//!
//! It parses RFC 4180: fields may be quoted, a quoted field may hold the
//! delimiter, a line break and a doubled quote, and a record ends at a line
//! break that is not inside quotes. A file that is not quoted still parses,
//! because the overwhelming majority of them are not.

/// The most records a reading keeps.
///
/// A table is drawn a row at a time, and a file of a million rows is not a file
/// anybody reads in a preview. The reading stops at this many records and says
/// so; the file itself is untouched, and its source is still there to read whole.
pub const MAX_ROWS: usize = 20_000;

/// The most records each side of a comparison keeps.
///
/// Aligning two tables costs the product of their lengths, so a comparison is
/// bounded far tighter than a reading: past this many records the rows are
/// paired by position instead of by content, and a pairing by position says
/// less than an alignment does, which the reading reports.
pub const MAX_DIFF_ROWS: usize = 5_000;

/// The most cells an alignment may spend before it pairs rows by position.
///
/// The alignment is the longest common subsequence of the two sides, which is
/// quadratic in the rows that remain once the common head and tail are taken
/// away. A million cells is four megabytes of table and a few milliseconds; a
/// file whose two sides share nothing is the case that would otherwise grow
/// without a bound.
const MAX_ALIGNMENT_CELLS: usize = 1_000_000;

/// The character that separates the fields of a record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delimiter {
    Comma,
    Semicolon,
    Tab,
    Pipe,
}

impl Delimiter {
    /// The character this delimiter is written with.
    pub fn as_char(self) -> char {
        match self {
            Self::Comma => ',',
            Self::Semicolon => ';',
            Self::Tab => '\t',
            Self::Pipe => '|',
        }
    }

    /// The delimiter a file's extension asks for, when its extension names one.
    ///
    /// `.tsv` and `.psv` are written with a character a `.csv` would have to
    /// guess at, so the extension answers for them; `.csv` says nothing about
    /// which of the two characters it uses, so it is detected.
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            "tsv" => Some(Self::Tab),
            "psv" => Some(Self::Pipe),
            _ => None,
        }
    }

    /// Every delimiter a detection may choose between.
    const CANDIDATES: [Self; 4] = [Self::Comma, Self::Semicolon, Self::Tab, Self::Pipe];
}

/// A delimited text file read as a table.
///
/// The first record is the header: it names the columns, and it is kept apart
/// from the rows so a reading can draw it once above them. A file whose first
/// record is data rather than names reads as a table whose columns have no
/// names, which is what it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    /// The character the fields were separated with.
    pub delimiter: Option<Delimiter>,
    /// The first record: the name of every column.
    pub columns: Vec<String>,
    /// The records after the header, each padded to the table's width.
    pub rows: Vec<Vec<String>>,
    /// How many records the file holds after the header, counted whole.
    pub total_rows: usize,
    /// Whether the reading stopped at [`MAX_ROWS`] rather than at the end.
    pub truncated: bool,
    /// The widest record, which is the number of columns a reading draws.
    pub width: usize,
}

impl Table {
    /// Whether this reading holds nothing at all.
    pub fn is_empty(&self) -> bool {
        self.columns.is_empty() && self.rows.is_empty()
    }
}

/// The delimiter a text is written with.
///
/// A hint answers outright: `.tsv` and `.psv` are written with a character no
/// detection would have to guess. Otherwise the first records are counted, and
/// the delimiter that separates the same number of fields on every one of them
/// wins; a file that holds none of the four is a comma, because a file named
/// `.csv` is a comma-separated one more often than it is anything else.
pub fn detect_delimiter(text: &str, hint: Option<Delimiter>) -> Delimiter {
    if let Some(delimiter) = hint {
        return delimiter;
    }
    let mut best = Delimiter::Comma;
    let mut best_score = 0usize;
    let mut best_fallback = 0usize;
    for candidate in Delimiter::CANDIDATES {
        let counts = records_of(text, candidate)
            .take(20)
            .map(|(_, count)| count)
            .collect::<Vec<_>>();
        // A delimiter that separates nothing is not a delimiter, and one that
        // separates a different number of fields on every line is a character
        // that happens to occur in the text.
        let Some(first) = counts.first().copied() else {
            continue;
        };
        // A line that holds one field holds no separator at all: every
        // candidate would score the same on a file of single columns, and the
        // one that happens to be tried first is not an answer.
        if first < 2 {
            continue;
        }
        let consistent = counts.iter().all(|count| *count == first);
        let score = if consistent { counts.len() * first } else { 0 };
        if score > best_score {
            best_score = score;
            best = candidate;
        }
        // A file whose records are ragged is consistent with nothing, so the
        // delimiter is the one that separates the most fields on any line: a
        // semicolon file whose rows do not all have the same width is still a
        // semicolon file, and reading it as commas would give one field per row.
        let fallback = counts.iter().copied().max().unwrap_or(0);
        if fallback > best_fallback {
            best_fallback = fallback;
            if best_score == 0 {
                best = candidate;
            }
        }
    }
    best
}

/// Find record boundaries once per candidate without allocating fields.
/// An empty slice is a blank physical record, not an explicitly quoted "".
fn records_of(text: &str, delimiter: Delimiter) -> impl Iterator<Item = (&str, usize)> {
    let separator = delimiter.as_char();
    let mut chars = text.char_indices().peekable();
    let mut start = 0;
    std::iter::from_fn(move || {
        if start == text.len() {
            return None;
        }
        let mut fields = 1;
        let mut quoted = false;
        let mut field_start = true;
        while let Some((at, ch)) = chars.next() {
            match ch {
                '"' if quoted && chars.next_if(|(_, next)| *next == '"').is_some() => {}
                '"' if quoted || field_start => quoted = !quoted,
                '\r' | '\n' if !quoted => {
                    let record = &text[start..at];
                    let crlf = ch == '\r' && chars.next_if(|(_, next)| *next == '\n').is_some();
                    start = at + 1 + usize::from(crlf);
                    return Some((record, fields));
                }
                value if !quoted && value == separator => fields += 1,
                _ => {}
            }
            field_start = !quoted && ch == separator;
        }
        let record = &text[start..];
        start = text.len();
        Some((record, fields))
    })
}

/// A delimited text read as a table.
///
/// `hint` is what the file's extension says about its delimiter, and `max_rows`
/// is how many records the reading keeps: the count is made over the whole file
/// either way, so a truncated reading can say how much of it there is.
pub fn parse(text: &str, hint: Option<Delimiter>, max_rows: usize) -> Table {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let delimiter = detect_delimiter(text, hint);
    // Count the entire source but only allocate cells for the header and
    // retained records. Ignore the final bare blank line, never a quoted one.
    let mut records = records_of(text, delimiter).peekable();
    let mut columns = Vec::new();
    let mut rows = Vec::new();
    let mut total = 0;
    while let Some((record, fields)) = records.next() {
        if record.is_empty() && records.peek().is_none() {
            break;
        }
        if columns.is_empty() {
            columns = parse_record(record, delimiter, fields);
        } else {
            total += 1;
            if rows.len() < max_rows {
                rows.push(parse_record(record, delimiter, fields));
            }
        }
    }
    let width = rows
        .iter()
        .map(Vec::len)
        .chain(std::iter::once(columns.len()))
        .max()
        .unwrap_or(0);
    columns.resize(width, String::new());
    let rows = rows
        .into_iter()
        .map(|mut row| {
            row.resize(width, String::new());
            row
        })
        .collect::<Vec<_>>();
    Table {
        delimiter: Some(delimiter),
        columns,
        rows,
        total_rows: total,
        truncated: total > max_rows,
        width,
    }
}

/// Unescape a record whose outer line terminator has already been removed.
fn parse_record(text: &str, delimiter: Delimiter, fields: usize) -> Vec<String> {
    let separator = delimiter.as_char();
    let mut record = Vec::with_capacity(fields);
    let mut field = String::new();
    let mut quoted = false;
    let mut field_started_quoted = false;
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '"' if quoted && characters.peek() == Some(&'"') => {
                characters.next();
                field.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if field.is_empty() && !field_started_quoted => {
                quoted = true;
                field_started_quoted = true;
            }
            '"' => field.push('"'),
            character if character == separator && !quoted => {
                record.push(std::mem::take(&mut field));
                field_started_quoted = false;
            }
            character => field.push(character),
        }
    }
    record.push(field);
    record
}

/// How a record of the new side stands against the old one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowChange {
    /// Both sides hold this record, and it is the same one.
    Unchanged,
    /// Both sides hold a record here and they are not the same one.
    Modified,
    /// Only the new side holds it.
    Added,
    /// Only the old side holds it.
    Removed,
}

/// One record of a comparison of two tables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowDiff {
    pub change: RowChange,
    /// The old side's record, when it has one.
    pub old: Option<Vec<String>>,
    /// The new side's record, when it has one.
    pub new: Option<Vec<String>>,
    /// The columns whose value is not the same on both sides.
    ///
    /// A record only one side holds has no column that changed: the whole row
    /// is the change.
    pub changed_columns: Vec<usize>,
}

impl RowDiff {
    /// Whether this record is one the new side does not hold as it was.
    pub fn is_change(&self) -> bool {
        self.change != RowChange::Unchanged
    }
}

/// The comparison of two readings of the same file.
///
/// The header is compared apart from the rows, because a file whose columns
/// were renamed or reordered is a file whose every row moved: pairing its rows
/// by content would say that nothing changed while every cell is in another
/// column. What the rows are compared by is the columns the new side holds, so
/// the comparison answers for the table that is on screen.
pub struct TableDiff {
    /// Whether the two sides name their columns the same way.
    pub columns_changed: bool,
    /// The rows of the new side, each with the old record it stands against.
    pub rows: Vec<RowDiff>,
    /// Whether either side was limited during parsing or comparison.
    pub truncated: bool,
}

/// Compares two readings of one file.
///
/// Rows are aligned by content, so a record that moved down a line is not two
/// changes. A file whose two sides share no head and no tail and are too long
/// to align is paired by position instead, which is the honest answer when
/// nothing better can be computed: a record that moved is then read as a
/// changed one.
pub fn diff(old: &Table, new: &Table) -> TableDiff {
    let truncated = old.truncated
        || new.truncated
        || old.rows.len() > MAX_DIFF_ROWS
        || new.rows.len() > MAX_DIFF_ROWS;
    let old_rows = &old.rows[..old.rows.len().min(MAX_DIFF_ROWS)];
    let new_rows = &new.rows[..new.rows.len().min(MAX_DIFF_ROWS)];
    // A file the old side does not hold has no columns to compare against, so
    // its columns did not change: every one of them is new, which the rows
    // already say.
    let columns_changed = !old.columns.is_empty() && old.columns != new.columns;
    let pairs = align(old_rows, new_rows);
    let rows = pairs
        .into_iter()
        .map(|(old_index, new_index)| {
            let old_row = old_index.map(|index| old_rows[index].clone());
            let new_row = new_index.map(|index| new_rows[index].clone());
            let change = match (&old_row, &new_row) {
                (Some(old_row), Some(new_row)) if old_row == new_row => RowChange::Unchanged,
                (Some(_), Some(_)) => RowChange::Modified,
                (Some(_), None) => RowChange::Removed,
                (None, Some(_)) => RowChange::Added,
                (None, None) => RowChange::Unchanged,
            };
            let changed_columns = match (&old_row, &new_row) {
                (Some(old_row), Some(new_row)) => (0..old_row.len().max(new_row.len()))
                    .filter(|column| old_row.get(*column) != new_row.get(*column))
                    .collect(),
                _ => Vec::new(),
            };
            RowDiff {
                change,
                old: old_row,
                new: new_row,
                changed_columns,
            }
        })
        .collect();
    TableDiff {
        columns_changed,
        rows,
        truncated,
    }
}

/// The pairs of row indexes the two sides share, in the order of the new side.
///
/// The common head and the common tail are taken first, which is what makes an
/// ordinary edit cheap: a change in the middle of a file leaves two short
/// remainders rather than two whole tables. What is left is aligned by the
/// longest common subsequence, or paired by position when there is too much of
/// it to align.
fn align(old: &[Vec<String>], new: &[Vec<String>]) -> Vec<(Option<usize>, Option<usize>)> {
    let mut head = 0usize;
    while head < old.len() && head < new.len() && old[head] == new[head] {
        head += 1;
    }
    let mut tail = 0usize;
    while tail < old.len() - head
        && tail < new.len() - head
        && old[old.len() - 1 - tail] == new[new.len() - 1 - tail]
    {
        tail += 1;
    }
    let old_middle = &old[head..old.len() - tail];
    let new_middle = &new[head..new.len() - tail];

    let mut pairs: Vec<(Option<usize>, Option<usize>)> =
        (0..head).map(|index| (Some(index), Some(index))).collect();
    pairs.extend(align_middle(old_middle, new_middle, head));
    pairs.extend((0..tail).map(|offset| {
        (
            Some(old.len() - tail + offset),
            Some(new.len() - tail + offset),
        )
    }));
    pair_changes(&mut pairs, old, new);
    pairs
}

/// Pairs the records one side lost with the records the other side gained.
///
/// The alignment above answers which records the two sides hold in common, and
/// that is not the question a table asks: a record whose second column changed
/// is a record both sides hold, and reading it as one record lost and another
/// gained says nothing about which cell moved. So the runs the alignment left
/// unpaired are paired here — the deletions that stand beside the insertions,
/// by position, and then whatever is left by what it resembles.
fn pair_changes(
    pairs: &mut Vec<(Option<usize>, Option<usize>)>,
    old: &[Vec<String>],
    new: &[Vec<String>],
) {
    // A record that is lost and the record that took its place, where they
    // stand: the deletions of a run against the insertions that follow it.
    let mut index = 0usize;
    while index < pairs.len() {
        if pairs[index].1.is_some() {
            index += 1;
            continue;
        }
        let removed_start = index;
        while index < pairs.len() && pairs[index].1.is_none() {
            index += 1;
        }
        let removed_end = index;
        let added_start = index;
        while index < pairs.len() && pairs[index].0.is_none() {
            index += 1;
        }
        let added_end = index;
        if removed_start == removed_end || added_start == added_end {
            continue;
        }
        let count = (removed_end - removed_start).min(added_end - added_start);
        for offset in 0..count {
            pairs[added_start + offset].0 = pairs[removed_start + offset].0;
            pairs[removed_start + offset] = (None, None);
        }
    }

    // What the runs left: a record that moved away from the ones it resembles.
    // Two records are the same record when at least half of their columns hold
    // the same value, which is what a changed cell in a row of several looks
    // like, and a row that shares nothing with another is not paired on a
    // guess.
    let mut budget = MAX_ALIGNMENT_CELLS;
    let mut taken = vec![false; pairs.len()];
    for removed in 0..pairs.len() {
        let Some(old_index) = pairs[removed].0.filter(|_| pairs[removed].1.is_none()) else {
            continue;
        };
        for added in 0..pairs.len() {
            if budget == 0 {
                break;
            }
            if taken[added] || pairs[added].0.is_some() {
                continue;
            }
            let Some(new_index) = pairs[added].1 else {
                continue;
            };
            budget -= 1;
            if resembles(&old[old_index], &new[new_index]) {
                pairs[added].0 = Some(old_index);
                pairs[removed] = (None, None);
                taken[added] = true;
                break;
            }
        }
    }
    pairs.retain(|pair| pair.0.is_some() || pair.1.is_some());
}

/// Whether two records are the same record with some of its cells changed.
fn resembles(old: &[String], new: &[String]) -> bool {
    let width = old.len().max(new.len());
    if width == 0 {
        return false;
    }
    let same = (0..width)
        .filter(|column| old.get(*column) == new.get(*column))
        .count();
    same * 2 >= width
}

/// The pairs of the rows between the common head and the common tail.
fn align_middle(
    old: &[Vec<String>],
    new: &[Vec<String>],
    offset: usize,
) -> Vec<(Option<usize>, Option<usize>)> {
    if old.is_empty() && new.is_empty() {
        return Vec::new();
    }
    if old.is_empty() {
        return (0..new.len())
            .map(|index| (None, Some(offset + index)))
            .collect();
    }
    if new.is_empty() {
        return (0..old.len())
            .map(|index| (Some(offset + index), None))
            .collect();
    }
    if old.len().saturating_mul(new.len()) > MAX_ALIGNMENT_CELLS {
        // Position is the only answer left, and it is said rather than hidden:
        // a record that moved is read as a changed one.
        let mut pairs = (0..old.len().min(new.len()))
            .map(|index| (Some(offset + index), Some(offset + index)))
            .collect::<Vec<_>>();
        pairs.extend(
            (old.len().min(new.len())..old.len()).map(|index| (Some(offset + index), None)),
        );
        pairs.extend(
            (old.len().min(new.len())..new.len()).map(|index| (None, Some(offset + index))),
        );
        return pairs;
    }

    // The longest common subsequence of the two remainders, read back from the
    // table of lengths: the walk from the end is what produces the pairs in
    // order.
    let (rows, columns) = (old.len(), new.len());
    let mut lengths = vec![0u32; (rows + 1) * (columns + 1)];
    let at = |row: usize, column: usize| row * (columns + 1) + column;
    for row in (0..rows).rev() {
        for column in (0..columns).rev() {
            lengths[at(row, column)] = if old[row] == new[column] {
                lengths[at(row + 1, column + 1)] + 1
            } else {
                lengths[at(row + 1, column)].max(lengths[at(row, column + 1)])
            };
        }
    }
    let mut pairs = Vec::new();
    let (mut row, mut column) = (0usize, 0usize);
    while row < rows && column < columns {
        if old[row] == new[column] {
            pairs.push((Some(offset + row), Some(offset + column)));
            row += 1;
            column += 1;
        } else if lengths[at(row + 1, column)] >= lengths[at(row, column + 1)] {
            pairs.push((Some(offset + row), None));
            row += 1;
        } else {
            pairs.push((None, Some(offset + column)));
            column += 1;
        }
    }
    pairs.extend((row..rows).map(|index| (Some(offset + index), None)));
    pairs.extend((column..columns).map(|index| (None, Some(offset + index))));
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_file_reads_as_its_records() {
        let table = parse("name,age\nAda,36\nGrace,45\n", None, MAX_ROWS);
        assert_eq!(table.delimiter, Some(Delimiter::Comma));
        assert_eq!(table.columns, ["name", "age"]);
        assert_eq!(table.rows, [["Ada", "36"], ["Grace", "45"]]);
        assert_eq!(table.total_rows, 2);
        assert!(!table.truncated);
        assert_eq!(table.width, 2);
    }

    #[test]
    fn a_quoted_field_holds_the_delimiter_a_break_and_a_quote() {
        let table = parse(
            "a,b\n\"one, two\",\"three\nfour\"\n\"say \"\"hi\"\"\",x\n",
            None,
            MAX_ROWS,
        );
        assert_eq!(table.rows[0], ["one, two", "three\nfour"]);
        assert_eq!(table.rows[1], ["say \"hi\"", "x"]);
    }

    #[test]
    fn detection_counts_records_not_physical_lines() {
        let input = "item,note;count\r\n\"first\r\nsecond, third, fourth\";1\r\nother;2\r\n";
        let table = parse(input, None, MAX_ROWS);
        assert_eq!(table.delimiter, Some(Delimiter::Semicolon));
        assert_eq!(table.columns, ["item,note", "count"]);
        assert_eq!(table.rows[0], ["first\r\nsecond, third, fourth", "1"]);
        assert_eq!(table.total_rows, 2);
    }

    #[test]
    fn a_final_explicit_empty_record_counts_even_past_the_preview_limit() {
        for ext in ["csv", "TSV", "psv"] {
            for ending in ["", "\n", "\r\n"] {
                let text = format!("name\nfirst\n\"\"{ending}");
                let hint = Delimiter::from_extension(ext);
                let table = parse(&text, hint, MAX_ROWS);
                assert_eq!(table.rows, [["first"], [""]]);
                let limited = parse(&text, hint, 1);
                assert_eq!(limited.total_rows, 2);
                assert!(limited.truncated);
                assert_eq!(limited.rows, [["first"]]);
                let old = parse("name\nfirst\n", hint, MAX_ROWS);
                assert_eq!(diff(&old, &table).rows[1].change, RowChange::Added);
            }
        }
    }

    #[test]
    fn a_break_written_as_crlf_is_one_break() {
        let table = parse("a,b\r\n1,2\r\n3,4\r\n", None, MAX_ROWS);
        assert_eq!(table.rows, [["1", "2"], ["3", "4"]]);
    }

    #[test]
    fn a_file_that_does_not_end_with_a_break_keeps_its_last_record() {
        let table = parse("a,b\n1,2", None, MAX_ROWS);
        assert_eq!(table.rows, [["1", "2"]]);
    }

    #[test]
    fn a_short_record_is_padded_to_the_width_of_the_table() {
        let table = parse("a,b,c\n1,2\n", None, MAX_ROWS);
        assert_eq!(table.width, 3);
        assert_eq!(table.rows[0], ["1", "2", ""]);
    }

    #[test]
    fn a_semicolon_file_is_detected_and_a_tab_file_is_asked_for_by_its_extension() {
        let detected = parse("a;b;c\n1;2;3\n", None, MAX_ROWS);
        assert_eq!(detected.delimiter, Some(Delimiter::Semicolon));
        assert_eq!(detected.rows, [["1", "2", "3"]]);

        let hinted = parse("a\tb\n1\t2\n", Delimiter::from_extension("tsv"), MAX_ROWS);
        assert_eq!(hinted.delimiter, Some(Delimiter::Tab));
        assert_eq!(hinted.rows, [["1", "2"]]);
    }

    #[test]
    fn a_ragged_file_is_still_read_with_the_delimiter_that_separates_the_most() {
        // Every line holds a different number of fields, so no delimiter is
        // consistent with the file; the one that separates the most fields is
        // still the semicolon, and reading it as commas would give one field
        // per record.
        let table = parse("a;b;c\n1;2\n3;4;5;6\n", None, MAX_ROWS);
        assert_eq!(table.delimiter, Some(Delimiter::Semicolon));
        assert_eq!(table.rows[0], ["1", "2", "", ""]);
        assert_eq!(table.rows[1], ["3", "4", "5", "6"]);
    }

    #[test]
    fn a_file_the_old_side_does_not_hold_has_no_columns_to_compare() {
        let old = parse("", None, MAX_ROWS);
        let new = parse("a,b\n1,2\n", None, MAX_ROWS);
        let compared = diff(&old, &new);
        assert!(
            !compared.columns_changed,
            "every column is new, which the rows already say"
        );
        assert_eq!(compared.rows[0].change, RowChange::Added);
    }

    #[test]
    fn a_byte_order_mark_is_not_the_first_column_name() {
        let table = parse("\u{feff}name,age\nAda,36\n", None, MAX_ROWS);
        assert_eq!(table.columns, ["name", "age"]);
    }

    #[test]
    fn a_reading_that_stops_says_how_much_of_the_file_there_is() {
        let text = "a\n1\n2\n3\n4\n";
        let table = parse(text, None, 2);
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.total_rows, 4);
        assert!(table.truncated);
    }

    #[test]
    fn a_diff_reports_truncation_even_when_parsing_already_applied_the_limit() {
        let text = format!("id,value\n{}", "1,ok\n".repeat(MAX_DIFF_ROWS));
        let exact = parse(&text, None, MAX_DIFF_ROWS);
        let extra = parse(&(text + "2,more\n"), None, MAX_DIFF_ROWS);
        assert!(!diff(&exact, &exact).truncated);
        for compared in [diff(&extra, &exact), diff(&exact, &extra)] {
            assert!(compared.truncated);
            assert_eq!(compared.rows.len(), MAX_DIFF_ROWS);
        }
    }

    #[test]
    fn an_empty_file_reads_as_an_empty_table() {
        let table = parse("", None, MAX_ROWS);
        assert!(table.is_empty());
        assert_eq!(table.width, 0);
    }

    #[test]
    fn a_changed_cell_is_named_and_a_moved_record_is_not_two_changes() {
        let old = parse("a,b\n1,2\n3,4\n5,6\n", None, MAX_ROWS);
        let new = parse("a,b\n1,2\n5,6\n3,9\n", None, MAX_ROWS);
        let compared = diff(&old, &new);
        assert!(!compared.columns_changed);
        let changes: Vec<RowChange> = compared.rows.iter().map(|row| row.change).collect();
        assert_eq!(
            changes,
            [
                RowChange::Unchanged,
                RowChange::Unchanged,
                RowChange::Modified
            ]
        );
        assert_eq!(compared.rows[2].changed_columns, [1]);
    }

    #[test]
    fn an_added_record_and_a_removed_record_are_told_apart() {
        let old = parse("a\n1\n2\n3\n", None, MAX_ROWS);
        let new = parse("a\n1\n3\n4\n", None, MAX_ROWS);
        let compared = diff(&old, &new);
        let changes: Vec<RowChange> = compared.rows.iter().map(|row| row.change).collect();
        assert_eq!(
            changes,
            [
                RowChange::Unchanged,
                RowChange::Removed,
                RowChange::Unchanged,
                RowChange::Added
            ]
        );
    }

    #[test]
    fn columns_that_were_renamed_are_a_change_of_their_own() {
        let old = parse("a,b\n1,2\n", None, MAX_ROWS);
        let new = parse("a,c\n1,2\n", None, MAX_ROWS);
        let compared = diff(&old, &new);
        assert!(compared.columns_changed);
        assert_eq!(compared.rows[0].change, RowChange::Unchanged);
    }

    #[test]
    fn two_sides_that_share_nothing_are_paired_by_position() {
        let old = parse("a\n1\n2\n", None, MAX_ROWS);
        let new = parse("a\nx\ny\n", None, MAX_ROWS);
        let compared = diff(&old, &new);
        assert!(compared
            .rows
            .iter()
            .all(|row| row.change == RowChange::Modified));
    }
}
