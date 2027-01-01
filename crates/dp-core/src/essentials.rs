//! "내 필수 모드": mods the admin wants in every server.
//!
//! One list for the whole program (`essentials.json` in the data folder). A server can be told to
//! do without one of them (`Project::without_essentials`). Publishing asks first when one is missing.

use serde::{Deserialize, Serialize};

use crate::classify::Place;
use crate::error::{Result, invalid, io};
use crate::project::{CLIENT, ItemSource, Project};
use crate::store::Store;

const FILE: &str = "essentials.json";
const MAX: usize = 60;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Essential {
    /// Modrinth project id
    pub id: String,
    pub slug: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
}

/// The list until the admin changes it
fn defaults() -> Vec<Essential> {
    [
        ("M4vJe1FJ", "caramel-chat", "caramelChat", "한글을 입력하는 동안 글자가 제자리에 보여요.", None),
        ("EsAfCjCV", "appleskin", "AppleSkin", "음식이 배고픔과 포만감을 얼마나 채우는지 보여 줘요.", Some(Place::Both)),
        ("MPCX6s5C", "not-enough-animations", "Not Enough Animations", "먹기·지도 보기 같은 동작이 다른 사람에게도 보여요.", None),
        ("zV5r3pPn", "3dskinlayers", "3D Skin Layers", "스킨의 겉옷을 입체로 보여 줘요.", None),
        ("aC3cM3Vq", "mouse-tweaks", "Mouse Tweaks", "마우스를 끌거나 휠을 굴려 아이템을 빠르게 옮겨요.", None),
        ("Wb5oqrBJ", "chat-heads", "Chat Heads", "채팅 앞에 말한 사람의 얼굴을 보여 줘요.", None),
        ("8shC1gFX", "betterf3", "BetterF3", "F3 화면을 색으로 나눠 읽기 쉽게 해요.", None),
        ("DnNYdJsx", "chatanimation", "Chat Animation [Smooth Chat]", "새 채팅이 부드럽게 올라와요.", None),
    ]
    .into_iter()
    .map(|(id, slug, title, why, place)| Essential { id: id.into(), slug: slug.into(), title: title.into(), why: why.into(), place })
    .collect()
}

pub fn list(store: &Store) -> Result<Vec<Essential>> {
    let path = store.root().join(FILE);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| invalid(format!("{FILE}: {e}"))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(defaults()),
        Err(e) => Err(io("read", &path)(e)),
    }
}

pub fn save(store: &Store, mut list: Vec<Essential>) -> Result<Vec<Essential>> {
    let mut seen = std::collections::HashSet::new();
    list.retain(|e| seen.insert(e.id.clone()));
    let id_ok = |s: &str| (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'/' | b'\\' | b'?' | b'#'));
    if list.len() > MAX || list.iter().any(|e| !id_ok(&e.id) || !id_ok(&e.slug) || e.title.trim().is_empty()) {
        return Err(invalid(format!("필수 모드는 {MAX}개까지 넣을 수 있어요.")));
    }
    let path = store.root().join(FILE);
    std::fs::create_dir_all(store.root()).map_err(io("create folder", store.root()))?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&list).expect("json")).map_err(io("write", &tmp))?;
    std::fs::rename(&tmp, &path).map_err(io("write", &path))?;
    Ok(list)
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// The admin put it in
    Here,
    /// The modpack brings it
    Pack,
    Missing,
    /// The admin said this server does without it
    Without,
}

/// Where a server stands. Players without a mod loader cannot use any of them: empty.
pub fn states(project: &Project, list: &[Essential]) -> Vec<(Essential, State)> {
    if project.loader.is_none() {
        return Vec::new();
    }
    list.iter()
        .map(|e| {
            let own = project.items.iter().find(|i| matches!(&i.source, ItemSource::Modrinth { project_id, .. } if *project_id == e.id));
            let pack = project.modpack.iter().flat_map(|m| &m.provides).find(|p| p.project_id == e.id);
            let state = if own.is_some_and(|i| i.placements.iter().any(|p| p.target == CLIENT)) {
                State::Here
            } else if pack.is_some_and(|p| p.side.client()) {
                State::Pack
            } else if project.without_essentials.contains(&e.id) {
                State::Without
            } else {
                State::Missing
            };
            (e.clone(), state)
        })
        .collect()
}

pub fn missing(project: &Project, list: &[Essential]) -> Vec<Essential> {
    states(project, list).into_iter().filter(|(_, s)| *s == State::Missing).map(|(e, _)| e).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_starts_with_defaults_and_keeps_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::at(tmp.path().to_path_buf());
        let mut l = list(&store).unwrap();
        assert_eq!(l.len(), 8);
        l.truncate(2);
        l.push(l[0].clone()); // listed twice: kept once
        assert_eq!(save(&store, l).unwrap().len(), 2);
        assert_eq!(list(&store).unwrap().len(), 2);
        let bad = Essential { id: "a/b".into(), slug: "x".into(), title: "x".into(), why: String::new(), place: None };
        assert!(save(&store, vec![bad]).is_err());
    }
}
