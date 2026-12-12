//! Line drawing characters (U+2500 to U+257F), by the weight of their four arms: left, up,
//! right and down. Written from their Unicode names. Dashed lines are drawn whole, and
//! rounded corners square.

/// 0 is no arm, 1 a light one, 2 a heavy one and 3 a double one. The three diagonals are
/// left to the font.
pub const ARMS: [Option<[u8; 4]>; 128] = [
    Some([1, 0, 1, 0]), Some([2, 0, 2, 0]), Some([0, 1, 0, 1]), Some([0, 2, 0, 2]), Some([1, 0, 1, 0]), Some([2, 0, 2, 0]), Some([0, 1, 0, 1]), Some([0, 2, 0, 2]),
    Some([1, 0, 1, 0]), Some([2, 0, 2, 0]), Some([0, 1, 0, 1]), Some([0, 2, 0, 2]), Some([0, 0, 1, 1]), Some([0, 0, 2, 1]), Some([0, 0, 1, 2]), Some([0, 0, 2, 2]),
    Some([1, 0, 0, 1]), Some([2, 0, 0, 1]), Some([1, 0, 0, 2]), Some([2, 0, 0, 2]), Some([0, 1, 1, 0]), Some([0, 1, 2, 0]), Some([0, 2, 1, 0]), Some([0, 2, 2, 0]),
    Some([1, 1, 0, 0]), Some([2, 1, 0, 0]), Some([1, 2, 0, 0]), Some([2, 2, 0, 0]), Some([0, 1, 1, 1]), Some([0, 1, 2, 1]), Some([0, 2, 1, 1]), Some([0, 1, 1, 2]),
    Some([0, 2, 1, 2]), Some([0, 2, 2, 1]), Some([0, 1, 2, 2]), Some([0, 2, 2, 2]), Some([1, 1, 0, 1]), Some([2, 1, 0, 1]), Some([1, 2, 0, 1]), Some([1, 1, 0, 2]),
    Some([1, 2, 0, 2]), Some([2, 2, 0, 1]), Some([2, 1, 0, 2]), Some([2, 2, 0, 2]), Some([1, 0, 1, 1]), Some([2, 0, 1, 1]), Some([1, 0, 2, 1]), Some([2, 0, 2, 1]),
    Some([1, 0, 1, 2]), Some([2, 0, 1, 2]), Some([1, 0, 2, 2]), Some([2, 0, 2, 2]), Some([1, 1, 1, 0]), Some([2, 1, 1, 0]), Some([1, 1, 2, 0]), Some([2, 1, 2, 0]),
    Some([1, 2, 1, 0]), Some([2, 2, 1, 0]), Some([1, 2, 2, 0]), Some([2, 2, 2, 0]), Some([1, 1, 1, 1]), Some([2, 1, 1, 1]), Some([1, 1, 2, 1]), Some([2, 1, 2, 1]),
    Some([1, 2, 1, 1]), Some([1, 1, 1, 2]), Some([1, 2, 1, 2]), Some([2, 2, 1, 1]), Some([1, 2, 2, 1]), Some([2, 1, 1, 2]), Some([1, 1, 2, 2]), Some([2, 2, 2, 1]),
    Some([2, 1, 2, 2]), Some([2, 2, 1, 2]), Some([1, 2, 2, 2]), Some([2, 2, 2, 2]), Some([1, 0, 1, 0]), Some([2, 0, 2, 0]), Some([0, 1, 0, 1]), Some([0, 2, 0, 2]),
    Some([3, 0, 3, 0]), Some([0, 3, 0, 3]), Some([0, 0, 3, 1]), Some([0, 0, 1, 3]), Some([0, 0, 3, 3]), Some([3, 0, 0, 1]), Some([1, 0, 0, 3]), Some([3, 0, 0, 3]),
    Some([0, 1, 3, 0]), Some([0, 3, 1, 0]), Some([0, 3, 3, 0]), Some([3, 1, 0, 0]), Some([1, 3, 0, 0]), Some([3, 3, 0, 0]), Some([0, 1, 3, 1]), Some([0, 3, 1, 3]),
    Some([0, 3, 3, 3]), Some([3, 1, 0, 1]), Some([1, 3, 0, 3]), Some([3, 3, 0, 3]), Some([3, 0, 3, 1]), Some([1, 0, 1, 3]), Some([3, 0, 3, 3]), Some([3, 1, 3, 0]),
    Some([1, 3, 1, 0]), Some([3, 3, 3, 0]), Some([3, 1, 3, 1]), Some([1, 3, 1, 3]), Some([3, 3, 3, 3]), Some([0, 0, 1, 1]), Some([1, 0, 0, 1]), Some([1, 1, 0, 0]),
    Some([0, 1, 1, 0]), None, None, None, Some([1, 0, 0, 0]), Some([0, 1, 0, 0]), Some([0, 0, 1, 0]), Some([0, 0, 0, 1]),
    Some([2, 0, 0, 0]), Some([0, 2, 0, 0]), Some([0, 0, 2, 0]), Some([0, 0, 0, 2]), Some([1, 0, 2, 0]), Some([0, 1, 0, 2]), Some([2, 0, 1, 0]), Some([0, 2, 0, 1]),
];
