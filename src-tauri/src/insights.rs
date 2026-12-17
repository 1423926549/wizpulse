use crate::models::{DiskInsight, DiskScanIndex};

const MIN_INSIGHT_BYTES: u64 = 100 * 1024 * 1024; // 100 MiB

struct KindMeta {
    kind: &'static str,
    tag: &'static str,
    title: &'static str,
    hint: &'static str,
}

const KINDS: [KindMeta; 8] = [
    KindMeta {
        kind: "recycle",
        tag: "立即可删",
        title: "Windows 回收站",
        hint: "清空回收站即可释放",
    },
    KindMeta {
        kind: "rust_target",
        tag: "构建缓存",
        title: "Rust target/ 产物",
        hint: "在项目中执行 cargo clean",
    },
    KindMeta {
        kind: "node_modules",
        tag: "依赖目录",
        title: "node_modules",
        hint: "可删除后重新安装依赖",
    },
    KindMeta {
        kind: "pkg_cache",
        tag: "依赖缓存",
        title: "包管理器缓存",
        hint: "可用对应工具清理缓存",
    },
    KindMeta {
        kind: "vm_image",
        tag: "超大镜像",
        title: "虚拟磁盘与镜像",
        hint: "确认不用后可归档或删除",
    },
    KindMeta {
        kind: "chat_cache",
        tag: "聊天缓存",
        title: "聊天软件本地文件",
        hint: "在客户端设置中清理缓存",
    },
    KindMeta {
        kind: "temp",
        tag: "临时文件",
        title: "临时文件目录",
        hint: "可安全清理过期临时文件",
    },
    KindMeta {
        kind: "downloads",
        tag: "下载目录",
        title: "下载文件夹",
        hint: "整理旧安装包与压缩包",
    },
];

#[derive(Default)]
struct Acc {
    total_size: u64,
    count: u32,
    best_size: u64,
    best_node_id: u32,
}

pub fn compute_disk_insights(index: &DiskScanIndex) -> Vec<DiskInsight> {
    if index.nodes.is_empty() {
        return Vec::new();
    }

    let mut accs: [Acc; 8] = Default::default();
    let mut stack: Vec<(u32, u16)> = Vec::with_capacity(256);
    stack.push((index.root_id, 0));

    while let Some((nid, mask)) = stack.pop() {
        let node = &index.nodes[nid as usize];
        let mut next_mask = mask;

        if nid != index.root_id {
            if let Some(kind_idx) = match_kind(index, nid) {
                let bit = 1u16 << kind_idx;
                if (mask & bit) == 0 {
                    let a = &mut accs[kind_idx];
                    a.total_size = a.total_size.saturating_add(node.size);
                    a.count += 1;
                    if node.size >= a.best_size {
                        a.best_size = node.size;
                        a.best_node_id = nid;
                    }
                    next_mask |= bit;
                }
            }
        }

        if node.is_dir {
            for &cid in &node.children {
                stack.push((cid, next_mask));
            }
        }
    }

    let mut out = Vec::new();
    for (i, a) in accs.iter().enumerate() {
        if a.count > 0 && a.total_size >= MIN_INSIGHT_BYTES {
            let meta = &KINDS[i];
            let hint = if a.count > 1 {
                format!("{} · {} 处", meta.hint, a.count)
            } else {
                meta.hint.to_string()
            };
            out.push(DiskInsight {
                kind: meta.kind.to_string(),
                tag: meta.tag.to_string(),
                title: meta.title.to_string(),
                hint,
                total_size: a.total_size,
                count: a.count,
                node_id: a.best_node_id,
                sample_path: index.full_path(a.best_node_id),
            });
        }
    }

    out.sort_unstable_by(|a, b| b.total_size.cmp(&a.total_size));
    out.truncate(6);
    out
}

fn match_kind(index: &DiskScanIndex, nid: u32) -> Option<usize> {
    let node = &index.nodes[nid as usize];
    let lower = node.name.to_ascii_lowercase();

    if node.is_dir {
        if lower == "$recycle.bin" {
            return Some(0);
        }
        if lower == "target" {
            let has_rust_sub = node.children.iter().any(|&cid| {
                let c = &index.nodes[cid as usize];
                if !c.is_dir {
                    return false;
                }
                let cl = c.name.to_ascii_lowercase();
                cl == "debug" || cl == "release"
            });
            if has_rust_sub {
                return Some(1);
            }
        }
        if lower == "node_modules" {
            return Some(2);
        }
        if matches!(
            lower.as_str(),
            ".m2" | ".gradle" | ".nuget" | "npm-cache" | ".pnpm-store" | ".cargo"
        ) {
            return Some(3);
        }
        if matches!(
            lower.as_str(),
            "xwechat_files" | "wechat files" | "tencent files" | "wxwork"
        ) {
            return Some(5);
        }
        if lower == "temp" || lower == "tmp" {
            return Some(6);
        }
        if lower == "downloads" {
            return Some(7);
        }
    } else if matches!(
        node.ext.as_str(),
        "vmdk" | "vhd" | "vhdx" | "vdi" | "qcow2" | "iso" | "wim" | "esd" | "ova"
    ) {
        return Some(4);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::mft::finalize_tree;
    use crate::models::DiskNode;

    fn dir(id: u32, parent: Option<u32>, name: &str, children: Vec<u32>) -> DiskNode {
        DiskNode {
            id,
            parent,
            name: name.into(),
            is_dir: true,
            size: 0,
            allocated: 0,
            file_count: 0,
            dir_count: 0,
            ext: String::new(),
            ext_category: 0,
            children,
        }
    }

    fn file(id: u32, parent: u32, name: &str, ext: &str, size: u64) -> DiskNode {
        DiskNode {
            id,
            parent: Some(parent),
            name: name.into(),
            is_dir: false,
            size,
            allocated: size,
            file_count: 1,
            dir_count: 0,
            ext: ext.into(),
            ext_category: 0,
            children: Vec::new(),
        }
    }

    #[test]
    fn test_compute_disk_insights_nested_and_sorted() {
        const MIB: u64 = 1024 * 1024;
        // Root (0) -> [proj(1), nm_outer(4), recycle(8), vm(10)]
        // proj(1) -> target(2) -> debug(3) -> x.rlib(11) 200 MiB
        // nm_outer(4) "node_modules" -> a(5) -> nm_inner(6) "node_modules" -> b.js(7) 150 MiB
        // recycle(8) "$RECYCLE.BIN" -> big.zip(9) 300 MiB
        // vm(10) "vm" -> win.vmdk(12) 500 MiB
        let nodes = vec![
            dir(0, None, "D:\\", vec![1, 4, 8, 10]),
            dir(1, Some(0), "proj", vec![2]),
            dir(2, Some(1), "target", vec![3]),
            dir(3, Some(2), "debug", vec![11]),
            dir(4, Some(0), "node_modules", vec![5]),
            dir(5, Some(4), "a", vec![6]),
            dir(6, Some(5), "node_modules", vec![7]),
            file(7, 6, "b.js", "js", 150 * MIB),
            dir(8, Some(0), "$RECYCLE.BIN", vec![9]),
            file(9, 8, "big.zip", "zip", 300 * MIB),
            dir(10, Some(0), "vm", vec![12]),
            file(11, 3, "x.rlib", "rlib", 200 * MIB),
            file(12, 10, "win.vmdk", "vmdk", 500 * MIB),
        ];

        let index = finalize_tree("D:\\".into(), 0, nodes, "test".into(), 1, None);
        let insights = compute_disk_insights(&index);

        assert_eq!(insights.len(), 4);
        assert_eq!(insights[0].kind, "vm_image");
        assert_eq!(insights[0].total_size, 500 * MIB);
        assert_eq!(insights[1].kind, "recycle");
        assert_eq!(insights[1].total_size, 300 * MIB);
        assert_eq!(insights[2].kind, "rust_target");
        assert_eq!(insights[2].total_size, 200 * MIB);
        assert_eq!(insights[3].kind, "node_modules");
        assert_eq!(insights[3].count, 1);
        assert_eq!(insights[3].total_size, 150 * MIB);
    }
}
