#[allow(dead_code)]
pub fn choose(value: i32, limit: i32) -> i32 {
    if value > 0 {
        if value > limit {
            value
        } else {
            limit
        }
    } else if value == 0 {
        1
    } else {
        2
    }
}

#[allow(dead_code, reason = "kept for compatibility")]
pub fn risky() {
    let _first = Some(1).unwrap();
    let _second = Some(2).expect("present");
    let _ = std::panic::catch_unwind(|| panic!("boom"));
    unsafe {
        let _ = 1;
    }
    let bump = |value: i32| value + 1;
    let _ = bump(1);
}

const FAIL: () = panic!("top-level");

pub fn complex(flag: bool, count: i32) -> i32 {
    let mut total = 0;
    if flag {
        if count > 0 {
            if flag {
                if count > 1 {
                    total += 1;
                } else {
                    total -= 1;
                }
            }
        } else {
            total += 2;
        }
    } else {
        total -= 2;
    }
    for index in 0..count {
        if flag && index > 0 {
            total += index;
        } else {
            total -= index;
        }
    }
    total
}
