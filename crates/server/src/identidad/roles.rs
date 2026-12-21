//! Roles, cargos y permisos: la única matriz del sistema.
//!
//! Control de acceso basado en roles con alcance y mínimo privilegio. Una
//! ruta pide un [Permiso]; quién lo tiene sale solo de [MATRIZ_ROLES] y
//! [MATRIZ_CARGOS]. Sin comodines: un permiso nuevo obliga a decidir.

use rusqlite::{Connection, params};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Permiso {
    // ---- de la instancia ----
    VerPersonas,
    AsignarRoles,
    AprobarRoles,
    RevocarRoles,
    ConfigurarInstancia,
    ModerarDenuncias,
    ResolverApelaciones,
    GestionarZona,
    VerDatosZona,
    PublicarOficial,
    VerAuditoria,
    VerificarAuditoria,
    VerTransparencia,
    // ---- de una junta o grupo ----
    PedirAyuda,
    CalmarAlertaAjena,
    ProbarSirena,
    InvitarVecinos,
    CambiarCodigo,
    GestionarMiembros,
    AsignarCargos,
    TraspasarPresidencia,
    Anunciar,
    QuitarAnuncios,
    RedactarActas,
    VerActas,
    VerFinanzas,
    GestionarFinanzas,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Rol {
    Administrador,
    Moderador,
    OperadorMunicipal,
    CuentaOficial,
    Auditor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cargo {
    Presidente,
    Secretario,
    Tesorero,
    Delegado,
    Miembro,
}

use Permiso::*;

/// Roles de la instancia. Separación de funciones: quien administra no modera
/// ni audita, y quien audita solo lee.
pub const MATRIZ_ROLES: &[(Rol, &[Permiso])] = &[
    (Rol::Administrador, &[VerPersonas, AsignarRoles, AprobarRoles, RevocarRoles, ConfigurarInstancia, VerAuditoria, VerTransparencia]),
    (Rol::Moderador, &[ModerarDenuncias, ResolverApelaciones, VerTransparencia]),
    (Rol::OperadorMunicipal, &[GestionarZona, VerDatosZona, VerTransparencia]),
    (Rol::CuentaOficial, &[PublicarOficial]),
    (Rol::Auditor, &[VerPersonas, VerAuditoria, VerificarAuditoria, VerTransparencia]),
];

/// Cargos de una junta de vecinos o grupo (alcance: ese grupo).
pub const MATRIZ_CARGOS: &[(Cargo, &[Permiso])] = &[
    (
        Cargo::Presidente,
        &[
            PedirAyuda, CalmarAlertaAjena, ProbarSirena, InvitarVecinos, CambiarCodigo, GestionarMiembros, AsignarCargos,
            TraspasarPresidencia, Anunciar, QuitarAnuncios, RedactarActas, VerActas, VerFinanzas,
        ],
    ),
    (Cargo::Secretario, &[PedirAyuda, CalmarAlertaAjena, ProbarSirena, InvitarVecinos, CambiarCodigo, Anunciar, QuitarAnuncios, RedactarActas, VerActas, VerFinanzas]),
    (Cargo::Tesorero, &[PedirAyuda, CalmarAlertaAjena, Anunciar, VerActas, VerFinanzas, GestionarFinanzas]),
    (Cargo::Delegado, &[PedirAyuda, CalmarAlertaAjena, ProbarSirena, InvitarVecinos, Anunciar, VerActas]),
    (Cargo::Miembro, &[PedirAyuda, VerActas]),
];

/// Pares de roles que una misma persona no puede tener a la vez.
pub const INCOMPATIBLES: &[(Rol, Rol)] = &[(Rol::Administrador, Rol::Moderador), (Rol::Administrador, Rol::Auditor), (Rol::Moderador, Rol::Auditor)];

/// Permisos de junta que exigen cuenta con MFA y step-up de los últimos 5 minutos.
pub const SENSIBLES_JUNTA: &[Permiso] = &[CambiarCodigo, GestionarMiembros, AsignarCargos, TraspasarPresidencia, GestionarFinanzas];

impl Permiso {
    pub fn de_instancia(self) -> bool {
        MATRIZ_ROLES.iter().any(|(_, ps)| ps.contains(&self))
    }
}

impl Rol {
    pub const TODOS: [Rol; 5] = [Rol::Administrador, Rol::Moderador, Rol::OperadorMunicipal, Rol::CuentaOficial, Rol::Auditor];

    pub fn clave(self) -> &'static str {
        match self {
            Rol::Administrador => "administrador",
            Rol::Moderador => "moderador",
            Rol::OperadorMunicipal => "operador_municipal",
            Rol::CuentaOficial => "cuenta_oficial",
            Rol::Auditor => "auditor",
        }
    }
    pub fn nombre(self) -> &'static str {
        match self {
            Rol::Administrador => "Administración de la instancia",
            Rol::Moderador => "Moderación",
            Rol::OperadorMunicipal => "Operación municipal",
            Rol::CuentaOficial => "Cuenta oficial verificada",
            Rol::Auditor => "Auditoría",
        }
    }
    pub fn desde(s: &str) -> Option<Rol> {
        Rol::TODOS.into_iter().find(|r| r.clave() == s)
    }
    pub fn permisos(self) -> &'static [Permiso] {
        MATRIZ_ROLES.iter().find(|(r, _)| *r == self).map(|(_, p)| *p).unwrap_or(&[])
    }
    pub fn puede(self, p: Permiso) -> bool {
        self.permisos().contains(&p)
    }
    /// Qué alcance admite: operación municipal pide comuna; oficial, instancia o comuna.
    pub fn admite(self, a: &Alcance) -> bool {
        match (self, a) {
            (Rol::OperadorMunicipal, Alcance::Comuna(_)) => true,
            (Rol::OperadorMunicipal, _) => false,
            (Rol::CuentaOficial, Alcance::Instancia | Alcance::Comuna(_)) => true,
            (_, Alcance::Instancia) => true,
            _ => false,
        }
    }
    pub fn incompatible(self, otro: Rol) -> bool {
        INCOMPATIBLES.iter().any(|&(a, b)| (a == self && b == otro) || (a == otro && b == self))
    }
}

impl Cargo {
    pub const TODOS: [Cargo; 5] = [Cargo::Presidente, Cargo::Secretario, Cargo::Tesorero, Cargo::Delegado, Cargo::Miembro];

    pub fn clave(self) -> &'static str {
        match self {
            Cargo::Presidente => "presidente",
            Cargo::Secretario => "secretario",
            Cargo::Tesorero => "tesorero",
            Cargo::Delegado => "delegado",
            Cargo::Miembro => "miembro",
        }
    }
    pub fn nombre(self) -> &'static str {
        match self {
            Cargo::Presidente => "Presidencia",
            Cargo::Secretario => "Secretaría",
            Cargo::Tesorero => "Tesorería",
            Cargo::Delegado => "Dirección o delegación de calle",
            Cargo::Miembro => "Vecino o vecina",
        }
    }
    pub fn desde(s: &str) -> Option<Cargo> {
        Cargo::TODOS.into_iter().find(|c| c.clave() == s)
    }
    pub fn permisos(self) -> &'static [Permiso] {
        MATRIZ_CARGOS.iter().find(|(c, _)| *c == self).map(|(_, p)| *p).unwrap_or(&[])
    }
    pub fn puede(self, p: Permiso) -> bool {
        self.permisos().contains(&p)
    }
    /// Cargos con poder: solo para quien tiene cuenta con MFA.
    pub fn con_poder(self) -> bool {
        matches!(self, Cargo::Presidente | Cargo::Secretario | Cargo::Tesorero)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Alcance {
    Instancia,
    Comuna(String),
    Grupo(i64),
}

impl Alcance {
    pub fn texto(&self) -> String {
        match self {
            Alcance::Instancia => String::new(),
            Alcance::Comuna(c) => format!("comuna:{c}"),
            Alcance::Grupo(g) => format!("grupo:{g}"),
        }
    }
    pub fn leer(s: &str) -> Option<Alcance> {
        if s.is_empty() {
            return Some(Alcance::Instancia);
        }
        if let Some(c) = s.strip_prefix("comuna:") {
            return comuna(c).map(Alcance::Comuna);
        }
        s.strip_prefix("grupo:").and_then(|g| g.parse().ok()).map(Alcance::Grupo)
    }
    /// ¿Una asignación con este alcance cubre lo pedido? La instancia cubre todo.
    pub fn cubre(&self, pedido: &Alcance) -> bool {
        matches!(self, Alcance::Instancia) || self == pedido
    }
}

/// Nombre de comuna normalizado (minúsculas, espacios simples). 2 a 40 letras.
pub fn comuna(s: &str) -> Option<String> {
    let n: String = super::contrasena::normalizar(s).to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    let ok = (2..=40).contains(&n.chars().count()) && n.chars().all(|c| c.is_alphabetic() || c == ' ' || c == '-' || c == '\'');
    ok.then_some(n)
}

#[derive(Debug, Clone, Serialize)]
pub struct Asignacion {
    pub id: i64,
    pub rol: Rol,
    pub nombre: &'static str,
    pub alcance: String,
    pub etiqueta: Option<String>,
    pub creado: i64,
    pub vence: Option<i64>,
}

/// Roles vigentes de una cuenta activa.
pub fn roles_de(c: &Connection, cuenta: i64, ahora: i64) -> rusqlite::Result<Vec<Asignacion>> {
    let mut st = c.prepare_cached(
        "SELECT r.id, r.rol, r.alcance, r.etiqueta, r.creado, r.vence FROM roles_asignados r JOIN cuentas k ON k.id = r.cuenta_id
          WHERE r.cuenta_id = ?1 AND k.estado = 'activa' AND (r.vence IS NULL OR r.vence > ?2) ORDER BY r.id",
    )?;
    let filas = st.query_map(params![cuenta, ahora], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
    })?;
    let mut v = Vec::new();
    for f in filas {
        let (id, rol, alcance, etiqueta, creado, vence) = f?;
        if let Some(rol) = Rol::desde(&rol) {
            v.push(Asignacion { id, rol, nombre: rol.nombre(), alcance, etiqueta, creado, vence });
        }
    }
    Ok(v)
}

pub fn tiene(c: &Connection, cuenta: i64, permiso: Permiso, alcance: &Alcance, ahora: i64) -> rusqlite::Result<bool> {
    Ok(roles_de(c, cuenta, ahora)?
        .iter()
        .any(|a| a.rol.puede(permiso) && Alcance::leer(&a.alcance).is_some_and(|x| x.cubre(alcance))))
}

pub fn permisos_de(c: &Connection, cuenta: i64, ahora: i64) -> rusqlite::Result<Vec<Permiso>> {
    let mut v: Vec<Permiso> = roles_de(c, cuenta, ahora)?.iter().flat_map(|a| a.rol.permisos().iter().copied()).collect();
    v.sort_by_key(|p| *p as u8);
    v.dedup();
    Ok(v)
}

/// La matriz completa, para la web y para quien audite.
pub fn matriz_json() -> serde_json::Value {
    serde_json::json!({
        "roles": MATRIZ_ROLES.iter().map(|(r, ps)| serde_json::json!({ "clave": r.clave(), "nombre": r.nombre(), "permisos": ps })).collect::<Vec<_>>(),
        "cargos": MATRIZ_CARGOS.iter().map(|(c, ps)| serde_json::json!({ "clave": c.clave(), "nombre": c.nombre(), "con_poder": c.con_poder(), "permisos": ps })).collect::<Vec<_>>(),
        "incompatibles": INCOMPATIBLES.iter().map(|(a, b)| [a.clave(), b.clave()]).collect::<Vec<_>>(),
        "sensibles_junta": SENSIBLES_JUNTA,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn separacion_de_funciones() {
        assert!(!Rol::Administrador.puede(ModerarDenuncias));
        assert!(!Rol::Moderador.puede(AsignarRoles));
        assert!(!Rol::Auditor.puede(AsignarRoles) && !Rol::Auditor.puede(ModerarDenuncias));
        assert!(Rol::Administrador.incompatible(Rol::Moderador));
        assert!(Rol::Auditor.incompatible(Rol::Administrador));
        assert!(!Rol::OperadorMunicipal.incompatible(Rol::CuentaOficial));
        // Nadie de la instancia tiene permisos de junta por su rol.
        for (_, ps) in MATRIZ_ROLES {
            assert!(ps.iter().all(|p| !MATRIZ_CARGOS.iter().any(|(_, cs)| cs.contains(p))));
        }
    }

    #[test]
    fn matriz_de_cargos() {
        assert!(Cargo::Presidente.puede(GestionarMiembros) && Cargo::Presidente.puede(AsignarCargos));
        assert!(!Cargo::Presidente.puede(GestionarFinanzas), "las finanzas las lleva tesorería");
        assert!(Cargo::Tesorero.puede(GestionarFinanzas) && !Cargo::Tesorero.puede(GestionarMiembros));
        assert!(Cargo::Secretario.puede(RedactarActas) && !Cargo::Secretario.puede(AsignarCargos));
        assert!(!Cargo::Delegado.puede(VerFinanzas) && Cargo::Delegado.puede(ProbarSirena));
        assert_eq!(Cargo::Miembro.permisos(), &[PedirAyuda, VerActas]);
        // Lo sensible solo lo tienen cargos con poder.
        for p in SENSIBLES_JUNTA {
            for (c, ps) in MATRIZ_CARGOS {
                if ps.contains(p) {
                    assert!(c.con_poder(), "{c:?} tiene {p:?}");
                }
            }
        }
    }

    #[test]
    fn alcances() {
        let nunoa = Alcance::leer("comuna:Ñuñoa").unwrap();
        assert_eq!(nunoa, Alcance::Comuna("ñuñoa".into()));
        assert!(Alcance::Instancia.cubre(&nunoa));
        assert!(nunoa.cubre(&Alcance::Comuna("ñuñoa".into())));
        assert!(!nunoa.cubre(&Alcance::Comuna("providencia".into())));
        assert!(!nunoa.cubre(&Alcance::Instancia));
        assert!(Rol::OperadorMunicipal.admite(&nunoa) && !Rol::OperadorMunicipal.admite(&Alcance::Instancia));
        assert!(!Rol::Administrador.admite(&nunoa));
        assert!(Alcance::leer("comuna:<script>").is_none());
    }
}
