use crate::models::{DiskScanIndex, FlameBar};
use std::collections::VecDeque;

pub fn compute_disk_flame(
    index: &DiskScanIndex,
    root_id: u32,
    max_depth: u8,
    min_fraction: f64,
    max_bars: usize,
) -> Vec<FlameBar> {
    let rid = root_id as usize;
    if rid >= index.nodes.len() || max_bars == 0 {
        return Vec::new();
    }

    let root = &index.nodes[rid];
    let mut bars = Vec::with_capacity(max_bars.min(1024));
    bars.push(FlameBar {
        id: root.id,
        parent_id: root.parent,
        is_rest: false,
        name: root.name.clone(),
        path: index.full_path(root.id),
        size: root.size,
        depth: 0,
        x0: 0.0,
        x1: 1.0,
        is_dir: root.is_dir,
        has_children: !root.children.is_empty(),
        ext: root.ext.clone(),
        ext_category: root.ext_category,
        branch: 0,
        file_count: root.file_count,
        dir_count: root.dir_count,
    });

    if !root.is_dir || root.children.is_empty() || root.size == 0 || max_depth == 0 {
        return bars;
    }

    let mut queue: VecDeque<(u32, u8, f64, f64, u16)> = VecDeque::new();
    queue.push_back((root_id, 0, 0.0, 1.0, 0));

    let mut next_root_branch = 0u16;

    while let Some((nid, depth, px0, px1, branch)) = queue.pop_front() {
        if bars.len() >= max_bars {
            break;
        }
        if depth >= max_depth {
            continue;
        }
        let node = &index.nodes[nid as usize];
        if !node.is_dir || node.children.is_empty() || node.size == 0 {
            continue;
        }

        let pw = px1 - px0;
        let parent_size = node.size as f64;
        let mut cur_x = px0;
        let mut rest_size = 0u64;
        let mut rest_count = 0u32;

        for &cid in &node.children {
            let child = &index.nodes[cid as usize];
            if child.size == 0 {
                continue;
            }
            let cw = pw * (child.size as f64 / parent_size);
            if cw < min_fraction {
                rest_size = rest_size.saturating_add(child.size);
                rest_count += 1;
                continue;
            }
            if bars.len() >= max_bars {
                break;
            }

            let child_branch = if depth == 0 {
                let b = next_root_branch;
                next_root_branch = next_root_branch.saturating_add(1);
                b
            } else {
                branch
            };

            let x0 = cur_x;
            let x1 = cur_x + cw;
            cur_x = x1;

            let has_children = !child.children.is_empty();
            bars.push(FlameBar {
                id: child.id,
                parent_id: Some(nid),
                is_rest: false,
                name: child.name.clone(),
                path: index.full_path(child.id),
                size: child.size,
                depth: depth + 1,
                x0,
                x1,
                is_dir: child.is_dir,
                has_children,
                ext: child.ext.clone(),
                ext_category: child.ext_category,
                branch: child_branch,
                file_count: child.file_count,
                dir_count: child.dir_count,
            });

            if child.is_dir && has_children && depth + 1 < max_depth {
                queue.push_back((child.id, depth + 1, x0, x1, child_branch));
            }
        }

        if rest_count > 0 && bars.len() < max_bars {
            let rw = pw * (rest_size as f64 / parent_size);
            if rw >= min_fraction {
                let rest_branch = if depth == 0 {
                    let b = next_root_branch;
                    next_root_branch = next_root_branch.saturating_add(1);
                    b
                } else {
                    branch
                };
                bars.push(FlameBar {
                    id: nid,
                    parent_id: Some(nid),
                    is_rest: true,
                    name: format!("其他 {} 项", rest_count),
                    path: index.full_path(nid),
                    size: rest_size,
                    depth: depth + 1,
                    x0: cur_x,
                    x1: cur_x + rw,
                    is_dir: false,
                    has_children: false,
                    ext: String::new(),
                    ext_category: 0,
                    branch: rest_branch,
                    file_count: rest_count,
                    dir_count: 0,
                });
            }
        }
    }

    bars
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::mft::finalize_tree;
    use crate::models::DiskNode;

    fn make_node(
        id: u32,
        parent: Option<u32>,
        name: &str,
        is_dir: bool,
        size: u64,
        ext: &str,
        children: Vec<u32>,
    ) -> DiskNode {
        DiskNode {
            id,
            parent,
            name: name.into(),
            is_dir,
            size,
            allocated: size,
            file_count: if is_dir { 0 } else { 1 },
            dir_count: 0,
            ext: ext.into(),
            ext_category: 0,
            children,
        }
    }

    #[test]
    fn test_compute_disk_flame_layout_and_rest_aggregation() {
        // Root (0) -> [dirA (1): 700, fileB (2): 290, tiny1 (3): 5, tiny2 (4): 5]
        // dirA (1) -> [subA (5): 400 -> [leaf (6): 400], fileA (7): 300]
        let nodes = vec![
            make_node(0, None, "D:\\", true, 0, "", vec![1, 2, 3, 4]),
            make_node(1, Some(0), "dirA", true, 0, "", vec![5, 7]),
            make_node(2, Some(0), "big.iso", false, 290, "iso", vec![]),
            make_node(3, Some(0), "t1.txt", false, 5, "txt", vec![]),
            make_node(4, Some(0), "t2.txt", false, 5, "txt", vec![]),
            make_node(5, Some(1), "subA", true, 0, "", vec![6]),
            make_node(6, Some(5), "deep.bin", false, 400, "bin", vec![]),
            make_node(7, Some(1), "fileA.dat", false, 300, "dat", vec![]),
        ];
        let index = finalize_tree("D:\\".into(), 0, nodes, "test".into(), 1, None);

        // min_fraction = 0.008 -> tiny1 (0.005) and tiny2 (0.005) each < 0.008, sum = 0.01 >= 0.008 -> rest bar!
        let bars = compute_disk_flame(&index, 0, 2, 0.008, 100);
        let root_bar = bars.iter().find(|b| b.depth == 0).unwrap();
        assert!((root_bar.x0 - 0.0).abs() < 1e-9);
        assert!((root_bar.x1 - 1.0).abs() < 1e-9);

        // Depth 1 bars should be contiguous and sum to 1.0
        let d1: Vec<&FlameBar> = bars.iter().filter(|b| b.depth == 1).collect();
        assert_eq!(d1.len(), 3); // dirA, big.iso, rest(2)
        assert!(d1.last().unwrap().is_rest);
        assert_eq!(d1.last().unwrap().name, "其他 2 项");
        let sum_d1: f64 = d1.iter().map(|b| b.x1 - b.x0).sum();
        assert!((sum_d1 - 1.0).abs() < 1e-9);
        for w in d1.windows(2) {
            assert!((w[0].x1 - w[1].x0).abs() < 1e-9);
        }

        // Depth 2 bars inside dirA should lie inside dirA's span and sum to dirA's width
        let dir_a = d1[0];
        let d2: Vec<&FlameBar> = bars.iter().filter(|b| b.depth == 2).collect();
        assert_eq!(d2.len(), 2);
        let sum_d2: f64 = d2.iter().map(|b| b.x1 - b.x0).sum();
        assert!((sum_d2 - (dir_a.x1 - dir_a.x0)).abs() < 1e-9);
        assert!(d2[0].x0 >= dir_a.x0 - 1e-9 && d2[1].x1 <= dir_a.x1 + 1e-9);

        // max_depth = 2 -> depth 3 (leaf inside subA) must not be emitted
        assert!(bars.iter().all(|b| b.depth <= 2));
    }
}
