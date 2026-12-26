//! 설정에서 크기 안내 상자 [x0, y0, x1, y1] 을 읽는다.
//! 점검이 켜져 있고 그 부품의 상자가 있을 때만 값을 준다.

use super::mode_of;
use crate::store::pyjson::Py;

pub fn box_of(v: &Py) -> Option<[f64; 4]> {
    let l = v.as_list()?;
    if l.len() != 4 {
        return None;
    }
    let mut b = [0.0; 4];
    for (slot, x) in b.iter_mut().zip(l) {
        *slot = x.finite_num()?;
    }
    (b[2] > b[0] && b[3] > b[1]).then_some(b)
}

pub fn box_for(setup_check: Option<&str>, size_guide: &Py, product: &str) -> Option<[f64; 4]> {
    mode_of(setup_check)?;
    if product.is_empty() {
        return None;
    }
    box_of(size_guide.as_dict()?.get(product)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::pyjson::loads;

    const PART_01: [f64; 4] = [112.0, 84.0, 912.0, 684.0];

    fn py(s: &str) -> Py {
        loads(s).expect("JSON")
    }

    #[test]
    fn size_guide_on_only_with_setup_check_and_a_valid_box_for_the_product() {
        let g = py(r#"{"PART-01": [112, 84, 912, 684]}"#);
        assert_eq!(box_for(Some("on"), &g, "PART-01"), Some(PART_01));
        assert_eq!(box_for(Some("reference"), &g, "PART-01"), Some(PART_01));
        for off in [None, Some(""), Some("old"), Some("ON"), Some("true"), Some("reference ")] {
            assert_eq!(box_for(off, &g, "PART-01"), None, "{off:?}");
        }
        for code in ["PART-02", "part-01", " PART-01", "PART-01 ", "PART", ""] {
            assert_eq!(box_for(Some("on"), &g, code), None, "{code:?}");
        }
        let two = py(r#"{"OTHER": [1, 2, 3, 4], "PART-01": [112.5, 84.25, 912.0, 684.75]}"#);
        assert_eq!(box_for(Some("on"), &two, "PART-01"), Some([112.5, 84.25, 912.0, 684.75]));
        assert_eq!(box_for(Some("on"), &two, "OTHER"), Some([1.0, 2.0, 3.0, 4.0]));
        assert_eq!(box_for(Some("on"), &two, "THIRD"), None);
        let empty = py(r#"{"": [112, 84, 912, 684]}"#);
        assert_eq!(box_for(Some("on"), &empty, ""), None);
    }

    #[test]
    fn size_guide_bad_values_are_off() {
        for g in ["null", "true", "1", "\"x\"", "\"PART-01\"", "[112, 84, 912, 684]", "[]", "{}"] {
            assert_eq!(box_for(Some("on"), &py(g), "PART-01"), None, "{g}");
        }
        assert_eq!(box_for(Some("on"), &Py::Null, "PART-01"), None);
        for b in [
            "null",
            "\"112, 84, 912, 684\"",
            "{\"x0\": 112, \"y0\": 84, \"x1\": 912, \"y1\": 684}",
            "[]",
            "[112, 84, 912]",
            "[112, 84, 912, 684, 1]",
            "[112, 84, \"912\", 684]",
            "[112, 84, 912, true]",
            "[false, 84, 912, 684]",
            "[112, 84, 912, null]",
            "[112, 84, [912], 684]",
            "[112, 84, NaN, 684]",
            "[112, 84, Infinity, 684]",
            "[-Infinity, 84, 912, 684]",
            "[112, 84, 112, 684]",
            "[112, 84, 111, 684]",
            "[112, 84, 912, 84]",
            "[112, 684, 912, 84]",
            "[912, 684, 112, 84]",
        ] {
            let v = py(b);
            assert_eq!(box_of(&v), None, "{b}");
            let g = py(&format!("{{\"PART-01\": {b}}}"));
            assert_eq!(box_for(Some("on"), &g, "PART-01"), None, "{b}");
            assert_eq!(box_for(Some("reference"), &g, "PART-01"), None, "{b}");
        }
        let nan = Py::List(vec![Py::Float(112.0), Py::Float(84.0), Py::Float(f64::NAN), Py::Float(684.0)]);
        assert_eq!(box_of(&nan), None);
        let big = Py::List(vec![Py::Int(112), Py::Int(84), Py::BigInt("9".repeat(400)), Py::Int(684)]);
        assert_eq!(box_of(&big), None, "끝없이 큰 정수는 수가 아니다");
    }

    #[test]
    fn size_guide_box_reads_ints_and_floats() {
        assert_eq!(box_of(&py("[112, 84, 912, 684]")), Some(PART_01));
        assert_eq!(box_of(&py("[112.0, 84.0, 912.0, 684.0]")), Some(PART_01));
        assert_eq!(box_of(&py("[112, 84.0, 912, 684.0]")), Some(PART_01));
        assert_eq!(box_of(&py("[0.5, 0.25, 0.75, 0.5]")), Some([0.5, 0.25, 0.75, 0.5]));
        assert_eq!(box_of(&py("[-10, -20, 5000, 4000]")), Some([-10.0, -20.0, 5000.0, 4000.0]));
        assert_eq!(box_of(&py("[1e2, 2e2, 3e2, 4e2]")), Some([100.0, 200.0, 300.0, 400.0]));
        let b = box_of(&py("[112, 84, 912, 684]")).unwrap();
        let again = Py::List(b.iter().map(|x| Py::Float(*x)).collect());
        assert_eq!(box_of(&again), Some(PART_01));
        assert_eq!(box_of(&py(&crate::store::pyjson::dumps(&again))), Some(PART_01));
    }
}
