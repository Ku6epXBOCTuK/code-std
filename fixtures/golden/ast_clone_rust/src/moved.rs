fn first(request: &Request) -> usize {
    let mut score = 0usize;
    if request.ready {
        for item in &request.items {
            if item.active && item.weight > 2 {
                score += item.weight;
            }
        }
    }
    score
}

fn second(request: &Request) -> usize {
    let baseline = 1usize;
    let mut score = baseline;
    if request.ready {
        for item in &request.items {
            if item.active && item.weight > 2 {
                score += item.weight;
            }
        }
    }
    score
}
