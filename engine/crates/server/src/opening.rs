//! What the engine takes away from a project as it opens it, made to the project read straight
//! from the bytes of its file (see `Store::open_with`): what [`proxy::owned_only`] makes to the
//! JSON of a project that is read from its JSON. The two make the same change, so that a project
//! is opened as the same project whichever way it is read.

use std::path::Path;

use columbina_model::Project;
use serde_json::json;

use crate::log::log;
use crate::proxy;

/// Take away from `project`, before it is checked, every proxy that is not where the engine
/// keeps them, in `dir`, the directory of the proxies of the project; and log each, as
/// [`proxy::owned_only`] takes it away from the JSON of a project and logs it.
pub fn owned_proxies_only(project: &mut Project, dir: &Path) {
    for media in &mut project.media {
        let Some(proxy) = &media.proxy else {
            continue;
        };
        if proxy::owned(dir, Path::new(&proxy.path)) {
            continue;
        }
        let path = proxy.path.clone();
        media.proxy = None;
        log(
            "proxy_dropped",
            &json!({
                "media": media.id,
                "path": path,
                "message": "the proxy is not in the directory of the proxies of the project",
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use columbina_model::Proxy;
    use columbina_store::{Store, PROJECT_FILE};

    use super::*;

    /// A proxy at `path` of the media of the sample.
    fn proxy(path: &Path) -> Proxy {
        Proxy {
            path: path.to_str().unwrap().to_owned(),
            width: 960,
            height: 540,
            codec: "prores".to_owned(),
            digest_of_source: Project::sample().media[0].identity.digest.clone(),
        }
    }

    #[test]
    fn a_project_opened_straight_or_from_its_json_keeps_only_the_proxies_of_its_own() {
        let root = tempfile::tempdir().unwrap();
        let proxies = proxy::proxy_dir(root.path());
        std::fs::create_dir_all(&proxies).unwrap();
        let elsewhere = root.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let mut project = Project::sample();
        let mut second = project.media[0].clone();
        second.id = "m2".to_owned();
        let mut third = project.media[0].clone();
        third.id = "m3".to_owned();
        project.media[0].proxy = Some(proxy(&proxies.join("m1-0123456789ab.mov")));
        second.proxy = Some(proxy(Path::new("cache/proxies/m2-0123456789ab.mov")));
        third.proxy = Some(proxy(&elsewhere.join("m3-0123456789ab.mov")));
        project.media.extend([second, third]);

        // As the engine writes it, `schema` first: read straight.
        let straight = serde_json::to_vec_pretty(&project).unwrap();
        // From a `Value`, its keys in order: `schema` is not first, and it is read from its JSON.
        let as_json = serde_json::to_vec_pretty(&serde_json::to_value(&project).unwrap()).unwrap();
        let mut opened = Vec::new();
        for bytes in [straight, as_json] {
            std::fs::write(root.path().join(PROJECT_FILE), bytes).unwrap();
            let (_, read) = Store::open_with(
                root.path(),
                |value| proxy::owned_only(value, &proxies),
                |project| owned_proxies_only(project, &proxies),
            )
            .unwrap();
            opened.push(read);
        }
        assert_eq!(opened[0], opened[1]);
        let kept: Vec<bool> = opened[0]
            .media
            .iter()
            .map(|media| media.proxy.is_some())
            .collect();
        assert_eq!(kept, [true, false, false]);
    }
}
