#[derive(Clone, Copy)]
pub struct HorrorStation {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    pub stream_url: &'static str,
    pub is_hls: bool,
}

pub const STATIONS: &[HorrorStation] = &[
    HorrorStation {
        id: "horror-theater",
        name: "Horror Theater",
        category: "Drama e histórias de horror",
        description: "Histórias de fantasmas, suspense e dramas clássicos",
        stream_url: "http://ec4.yesstreaming.net:1230/stream",
        is_hls: false,
    },
    HorrorStation {
        id: "night-shift-late-show",
        name: "The Night Shift: The Late Show",
        category: "Audiodramas clássicos",
        description: "Inner Sanctum, The Mysterious Traveler e áudio de filmes de horror",
        stream_url: "https://stupidpotato.com/night-shift-late-show/live",
        is_hls: false,
    },
    HorrorStation {
        id: "starbase-479",
        name: "Starbase 479",
        category: "Paranormal e mistérios",
        description: "Arquivo de Art Bell, OVNIs e relatos inexplicáveis",
        stream_url: "https://cast1.radiostreamserver.com/stream/starbase479/stream.pls",
        is_hls: false,
    },
    HorrorStation {
        id: "kgra",
        name: "KGRA Digital Broadcasting",
        category: "Talk paranormal",
        description: "Programas sobre fenômenos paranormais, mistérios e casos inexplicáveis",
        stream_url: "https://www.radioking.com/play/kgra-digital-broadcasting/508184",
        is_hls: false,
    },
];

pub fn find_station(id: &str) -> Option<&'static HorrorStation> {
    STATIONS.iter().find(|station| station.id == id)
}

#[cfg(test)]
mod tests {
    use super::{find_station, STATIONS};

    #[test]
    fn horror_station_ids_are_unique() {
        for (index, station) in STATIONS.iter().enumerate() {
            assert!(!STATIONS[index + 1..].iter().any(|other| other.id == station.id));
        }
    }

    #[test]
    fn finds_each_registered_station() {
        for station in STATIONS {
            assert_eq!(find_station(station.id).map(|found| found.name), Some(station.name));
        }
    }
}
