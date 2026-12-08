// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use git_engine::RepoHandle;
use test_fixtures::Fixture;

fn tagged() -> Fixture {
    let f = test_fixtures::linear(3).unwrap();
    f.git(&["tag", "v1.0.0"]).unwrap();
    f.git_at(20, &["tag", "-a", "v2.0.0", "-m", "release two"])
        .unwrap();
    f.git(&["tag", "old", "HEAD~2"]).unwrap();
    f
}

#[test]
fn lists_every_tag() {
    let f = tagged();
    let repo = RepoHandle::open(f.path()).unwrap();
    let names: Vec<String> = repo.tags().unwrap().into_iter().map(|t| t.name).collect();
    assert_eq!(
        names,
        vec!["old", "v1.0.0", "v2.0.0"],
        "tags come back sorted"
    );
}

#[test]
fn a_lightweight_tag_points_straight_at_its_commit() {
    let f = tagged();
    let repo = RepoHandle::open(f.path()).unwrap();
    let tag = repo
        .tags()
        .unwrap()
        .into_iter()
        .find(|t| t.name == "v1.0.0")
        .unwrap();

    assert!(!tag.is_annotated);
    assert_eq!(tag.oid, f.oid("HEAD").unwrap());
}

#[test]
fn an_annotated_tag_resolves_to_the_commit_it_marks() {
    let f = tagged();
    let repo = RepoHandle::open(f.path()).unwrap();
    let tag = repo
        .tags()
        .unwrap()
        .into_iter()
        .find(|t| t.name == "v2.0.0")
        .unwrap();

    assert!(tag.is_annotated);
    assert_eq!(tag.oid, f.oid("HEAD").unwrap());
}

#[test]
fn a_tag_on_an_older_commit_keeps_its_own_target() {
    let f = tagged();
    let repo = RepoHandle::open(f.path()).unwrap();
    let tag = repo
        .tags()
        .unwrap()
        .into_iter()
        .find(|t| t.name == "old")
        .unwrap();

    assert_eq!(tag.oid, f.oid("HEAD~2").unwrap());
}

#[test]
fn tags_carry_their_full_ref_name() {
    let f = tagged();
    let repo = RepoHandle::open(f.path()).unwrap();
    let tag = repo.tags().unwrap().into_iter().next().unwrap();
    assert!(tag.full_name.starts_with("refs/tags/"));
}

#[test]
fn a_repository_without_tags_returns_an_empty_list() {
    let f = test_fixtures::linear(2).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    assert!(repo.tags().unwrap().is_empty());
}

#[test]
fn tags_of_trees_and_of_tags_peel_like_git() {
    let f = tagged();
    let tree = f.oid("HEAD^{tree}").unwrap();
    f.git(&["tag", "tree-tag", &tree]).unwrap();
    f.git_at(30, &["tag", "-a", "nested", "v2.0.0", "-m", "tag of a tag"])
        .unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let tags = repo.tags().unwrap();
    let find = |name: &str| tags.iter().find(|t| t.name == name).unwrap();

    let tree_tag = find("tree-tag");
    assert_eq!(tree_tag.oid, tree);
    assert!(!tree_tag.is_annotated);
    assert!(!tree_tag.points_to_commit);

    let nested = find("nested");
    assert_eq!(nested.oid, f.oid("HEAD").unwrap());
    assert!(nested.is_annotated);
    assert!(nested.points_to_commit);
    assert!(find("v1.0.0").points_to_commit);
}

#[test]
fn packing_the_refs_changes_no_tag() {
    let f = tagged();
    let tree = f.oid("HEAD^{tree}").unwrap();
    f.git(&["tag", "tree-tag", &tree]).unwrap();
    f.git_at(30, &["tag", "-a", "nested", "v2.0.0", "-m", "tag of a tag"])
        .unwrap();
    let loose = RepoHandle::open(f.path()).unwrap().tags().unwrap();

    f.git(&["pack-refs", "--all"]).unwrap();
    let packed = RepoHandle::open(f.path()).unwrap().tags().unwrap();

    assert_eq!(loose, packed);
}
