//! Lists the reader puts in an order of their own: what is remembered against what exists now.

/// `item` just after the neighbour before it in `usual` that `list` holds, else at its head.
pub fn put_at_usual_place<T: PartialEq + Clone>(list: &mut Vec<T>, item: &T, usual: &[T]) {
    let before = usual.iter().position(|held| held == item).unwrap_or(0);
    let at = usual[..before]
        .iter()
        .rev()
        .find_map(|neighbour| list.iter().position(|held| held == neighbour))
        .map_or(0, |at| at + 1);

    list.insert(at, item.clone());
}

/// `usual` in the remembered order: what is gone is left out, what is new comes at its usual place.
pub fn arranged<T: PartialEq + Clone>(usual: &[T], remembered: &[T]) -> Vec<T> {
    let mut list: Vec<T> = Vec::with_capacity(usual.len());

    for item in remembered {
        if usual.contains(item) && !list.contains(item) {
            list.push(item.clone());
        }
    }

    for item in usual {
        if !list.contains(item) {
            put_at_usual_place(&mut list, item, usual);
        }
    }

    list
}

/// `item`, wherever it stood, next to `beside`; unchanged when `beside` is not in the list.
pub fn moved<T: PartialEq + Clone>(list: &[T], item: &T, beside: &T, after: bool) -> Vec<T> {
    let mut moved: Vec<T> = list.iter().filter(|held| *held != item).cloned().collect();
    let Some(at) = moved.iter().position(|held| held == beside) else {
        return list.to_vec();
    };

    moved.insert(at + usize::from(after), item.clone());
    moved
}

/// The neighbour `by` steps away from `item`, none past either end.
pub fn neighbour<'a, T: PartialEq>(list: &'a [T], item: &T, by: isize) -> Option<&'a T> {
    let at = list.iter().position(|held| held == item)?;

    list.get(at.checked_add_signed(by)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_item_comes_after_its_usual_neighbour_and_a_removed_one_is_left_out() {
        assert_eq!(arranged(&["a", "b", "c"], &[]), ["a", "b", "c"]);
        assert_eq!(
            arranged(&["a", "b", "c", "d"], &["c", "gone", "b", "c"]),
            ["a", "c", "d", "b"]
        );
        assert!(arranged(&[], &["a", "b"]).is_empty());
    }

    #[test]
    fn an_item_moves_beside_another_from_either_side() {
        let list = ["a", "b", "c", "d"];

        assert_eq!(moved(&list, &"a", &"c", true), ["b", "c", "a", "d"]);
        assert_eq!(moved(&list, &"d", &"a", false), ["d", "a", "b", "c"]);
        assert_eq!(moved(&list, &"b", &"b", true), list);
        assert_eq!(moved(&list, &"a", &"elsewhere", true), list);
        assert_eq!(
            moved(&list, &"new", &"d", true),
            ["a", "b", "c", "d", "new"]
        );
    }

    #[test]
    fn a_step_stops_at_both_ends() {
        let list = ["a", "b"];

        assert_eq!(neighbour(&list, &"a", 1), Some(&"b"));
        assert_eq!(neighbour(&list, &"a", -1), None);
        assert_eq!(neighbour(&list, &"b", 1), None);
        assert_eq!(neighbour(&list, &"gone", 1), None);
    }
}
