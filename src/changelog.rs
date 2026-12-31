//! Novedades de cada version de la app, incluidas en el ejecutable: se ven sin conexion y en los
//! dos idiomas. Cada version nueva agrega aqui su entrada en el mismo commit que la publica.

use crate::updater::CURRENT_VERSION;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Changed,
    Fixed,
}

pub struct Change {
    pub kind: ChangeKind,
    pub es: &'static str,
    pub en: &'static str,
}

pub struct ReleaseDate {
    pub year: i16,
    pub month: i8,
    pub day: i8,
}

pub struct Release {
    pub version: &'static str,
    pub date: ReleaseDate,
    pub changes: &'static [Change],
}

const fn date(year: i16, month: i8, day: i8) -> ReleaseDate {
    ReleaseDate { year, month, day }
}

const fn added(es: &'static str, en: &'static str) -> Change {
    Change { kind: ChangeKind::Added, es, en }
}

const fn changed(es: &'static str, en: &'static str) -> Change {
    Change { kind: ChangeKind::Changed, es, en }
}

const fn fixed(es: &'static str, en: &'static str) -> Change {
    Change { kind: ChangeKind::Fixed, es, en }
}

// De la mas nueva a la mas antigua
pub const RELEASES: &[Release] = &[
    Release {
        version: "0.7.1",
        date: date(2026, 12, 31),
        changes: &[added(
            "Novedades: qué trajo cada versión de la app. Se abre desde la barra inferior y una vez después de actualizar.",
            "What's new: what each app version brought. It opens from the status bar and once after an update.",
        )],
    },
    Release {
        version: "0.7.0",
        date: date(2026, 12, 30),
        changes: &[added(
            "Filtro en los Recuerdos del catálogo: todos, los que te faltan o los obtenidos, para un héroe o para todos.",
            "Filter for the catalog souvenirs: all, missing or obtained, for one hero or for all of them.",
        )],
    },
    Release {
        version: "0.6.0",
        date: date(2026, 12, 17),
        changes: &[
            added(
                "Puedes marcar un Recuerdo como obtenido desde el catálogo. Es la misma marca del Checklist.",
                "You can mark a souvenir as obtained from the catalog. It is the same mark as in the Checklist.",
            ),
            changed(
                "Todos los buscadores aceptan nombres en español o inglés, sin importar mayúsculas ni acentos, y tienen un botón para borrar.",
                "Every search accepts Spanish or English names, ignoring case and accents, and has a clear button.",
            ),
            changed("Pestañas con un nuevo diseño.", "Tabs have a new design."),
            changed(
                "El catálogo ya no muestra los items que el juego trae sin icono.",
                "The catalog no longer shows items the game ships without an icon.",
            ),
            changed(
                "El resumen de una partida muestra solo las muertes.",
                "The match summary shows only deaths.",
            ),
        ],
    },
    Release {
        version: "0.5.0",
        date: date(2026, 12, 17),
        changes: &[
            added(
                "Al terminar una partida, la app busca datos nuevos de Dota 2 y una versión nueva de la app.",
                "When a match ends, the app looks for new Dota 2 data and a new app version.",
            ),
            changed(
                "En la tienda, los items de tu build llevan un borde azul con la palabra \"Builder\" sobre el propio item.",
                "In the shop, the items of your build get a blue outline with the word \"Builder\" over the item itself.",
            ),
            changed(
                "La sección del inventario muestra solo lo que tienes en el inventario.",
                "The inventory section lists only what is in your inventory.",
            ),
            changed(
                "Los items comprados dicen \"Inventario\" o, si quedaron dentro de otro item, \"Armado\".",
                "Bought items read \"Inventory\" or, when they are inside another item, \"Crafted\".",
            ),
        ],
    },
    Release {
        version: "0.4.1",
        date: date(2026, 12, 17),
        changes: &[
            fixed(
                "El catálogo ya no incluye items que ningún héroe del evento puede conseguir.",
                "The catalog no longer includes items that no hero of the event can get.",
            ),
            fixed(
                "Al agregar items a una build aparecen solo los que ese héroe puede conseguir.",
                "Adding items to a build lists only the ones that hero can get.",
            ),
        ],
    },
    Release {
        version: "0.4.0",
        date: date(2026, 12, 17),
        changes: &[
            added(
                "Builder: una build por héroe, que armas en su pestaña o desde el catálogo.",
                "Builder: one build per hero, edited in its own tab or from the catalog.",
            ),
            added(
                "En partida, el overlay, la tienda y los árboles fijados marcan lo que te falta de la build.",
                "During a match, the overlay, the shop and the pinned trees mark what is missing from the build.",
            ),
            changed(
                "En la ventana principal, el árbol de un item que ya tienes se ve completo y la lista marca los componentes usados.",
                "In the main window, the tree of an item you own is shown in full and the list marks the components used.",
            ),
            changed(
                "Si la app ya está abierta, abrirla otra vez trae su ventana al frente.",
                "If the app is already open, opening it again brings its window to the front.",
            ),
        ],
    },
    Release {
        version: "0.3.0",
        date: date(2026, 12, 17),
        changes: &[added(
            "La barra inferior muestra la versión de la app y un botón para buscar actualizaciones.",
            "The status bar shows the app version and a button to check for updates.",
        )],
    },
    Release {
        version: "0.2.1",
        date: date(2026, 12, 17),
        changes: &[fixed(
            "El aviso de versión nueva podía no aparecer cuando GitHub limitaba las consultas.",
            "The new version notice could fail to appear when GitHub limited the requests.",
        )],
    },
    Release {
        version: "0.2.0",
        date: date(2026, 12, 17),
        changes: &[added("La app tiene un icono propio.", "The app has its own icon.")],
    },
    Release {
        version: "0.1.0",
        date: date(2026, 12, 17),
        changes: &[added(
            "Primera versión pública: compendio, overlay sobre el juego, árboles fijados, lectura de la tienda, historial de partidas, checklist y actualización desde la app.",
            "First public version: compendium, in-game overlay, pinned trees, shop reading, match history, checklist and in-app updates.",
        )],
    },
];

// La app no compila si la version de Cargo.toml no tiene sus novedades al principio de la lista
const _: () = assert!(
    same_text(RELEASES[0].version, CURRENT_VERSION),
    "falta en RELEASES la entrada de la version de Cargo.toml"
);

// `==` entre textos todavia no se puede usar al compilar
const fn same_text(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut index = 0;
    while index < a.len() {
        if a[index] != b[index] {
            return false;
        }
        index += 1;
    }
    true
}
