//! Finding what a person types in a name, whatever its case: `I` is a capital `ı` in Turkish and a capital `i`
//! elsewhere, and `İ` is a capital `i`. A name in a graph may be of either kind, so both readings find it.

/// What a person typed, to look for in names.
pub(crate) struct Typed([String; 2]);

/// Where in a name the typed letters are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fit {
    /// They are all of it.
    Whole,
    /// It begins with them.
    Start,
    /// They are somewhere in it.
    Inside,
}

/// The text in small letters, by Turkish rules and by all others'.
fn folded(text: &str) -> [String; 2] {
    let fold = |dotless: &str| {
        let mut small = String::with_capacity(text.len());
        for letter in text.chars() {
            match letter {
                'I' => small.push_str(dotless),
                // Unicode's own rule leaves a dot of its own behind the i, which nobody types
                'İ' => small.push('i'),
                _ => small.extend(letter.to_lowercase()),
            }
        }
        small
    };
    [fold("ı"), fold("i")]
}

impl Typed {
    pub(crate) fn new(text: &str) -> Self {
        Self(folded(text))
    }

    /// How the name has the typed letters, if it does.
    pub(crate) fn fit(&self, name: &str) -> Option<Fit> {
        let names = folded(name);
        let any = |is_so: fn(&str, &str) -> bool| self.0.iter().zip(&names).any(|(typed, name)| is_so(name, typed));
        if any(|name, typed| name == typed) {
            Some(Fit::Whole)
        } else if any(|name, typed| name.starts_with(typed)) {
            Some(Fit::Start)
        } else {
            any(|name, typed| name.contains(typed)).then_some(Fit::Inside)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_found_in_either_case_by_turkish_rules() {
        for (typed, name, fit) in [
            ("istanbul", "İstanbul", Some(Fit::Whole)),
            ("İST", "istanbul", Some(Fit::Start)),
            ("ısparta", "ISPARTA", Some(Fit::Whole)),
            ("ISPARTA", "ısparta", Some(Fit::Whole)),
            ("kapı", "ANA KAPI", Some(Fit::Inside)),
            ("iptal", "SİPARİŞ İPTAL", Some(Fit::Inside)),
            // and by all others'
            ("file", "FILE", Some(Fit::Whole)),
            ("ID", "paid", Some(Fit::Inside)),
            ("ğüşöç", "ĞÜŞÖÇ", Some(Fit::Whole)),
            ("", "order", Some(Fit::Start)),
            // two letters, not one
            ("ısı", "isi", None),
            ("kapi", "kapı", None),
        ] {
            assert_eq!(Typed::new(typed).fit(name), fit, "{typed} in {name}");
        }
    }
}
