fn main() {
    let first = Some(1u8).unwrap();
    let second = Some(2u8).expect("nested binary");
    println!("{first} {second}");
}
