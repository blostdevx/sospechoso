-- Identidad. Las cuentas no dependen de un dispositivo: «Borrar mis datos»
-- solo desliga el teléfono (cuenta_dispositivos en cascada).
CREATE TABLE IF NOT EXISTS cuentas(
  id INTEGER PRIMARY KEY,
  usuario TEXT NOT NULL,
  usuario_clave TEXT NOT NULL UNIQUE,
  webauthn_id BLOB NOT NULL UNIQUE,
  estado TEXT NOT NULL DEFAULT 'pendiente',
  clave_hash BLOB,
  clave_sal BLOB,
  clave_params TEXT,
  clave_pepper TEXT,
  creada INTEGER NOT NULL,
  activada INTEGER
);
CREATE TABLE IF NOT EXISTS cuenta_dispositivos(
  dispositivo_id INTEGER PRIMARY KEY REFERENCES dispositivos(id) ON DELETE CASCADE,
  cuenta_id INTEGER NOT NULL REFERENCES cuentas(id) ON DELETE CASCADE,
  vinculado INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS cuenta_dispositivos_cuenta ON cuenta_dispositivos(cuenta_id);
-- Google o correo: solo huellas (HMAC con la clave maestra), nunca el dato.
CREATE TABLE IF NOT EXISTS cuenta_externa(
  cuenta_id INTEGER PRIMARY KEY REFERENCES cuentas(id) ON DELETE CASCADE,
  via TEXT NOT NULL CHECK (via IN ('google', 'correo')),
  huella TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS externa_reposo(huella TEXT PRIMARY KEY, hasta INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS cuenta_passkeys(
  id INTEGER PRIMARY KEY,
  cuenta_id INTEGER NOT NULL REFERENCES cuentas(id) ON DELETE CASCADE,
  cred_id BLOB NOT NULL UNIQUE,
  nombre TEXT NOT NULL,
  datos TEXT NOT NULL,
  sincronizada INTEGER NOT NULL DEFAULT 0,
  creada INTEGER NOT NULL,
  ultimo_uso INTEGER
);
CREATE TABLE IF NOT EXISTS cuenta_totp(
  id INTEGER PRIMARY KEY,
  cuenta_id INTEGER NOT NULL REFERENCES cuentas(id) ON DELETE CASCADE,
  cifrado BLOB NOT NULL,
  clave_id TEXT NOT NULL,
  confirmado INTEGER NOT NULL DEFAULT 0,
  ultimo_paso INTEGER NOT NULL DEFAULT 0,
  creado INTEGER NOT NULL,
  UNIQUE(cuenta_id, confirmado)
);
CREATE TABLE IF NOT EXISTS cuenta_recuperacion(
  id INTEGER PRIMARY KEY,
  cuenta_id INTEGER NOT NULL REFERENCES cuentas(id) ON DELETE CASCADE,
  pista INTEGER NOT NULL,
  sal BLOB NOT NULL,
  hash BLOB NOT NULL,
  clave_id TEXT NOT NULL,
  usado INTEGER
);
CREATE INDEX IF NOT EXISTS cuenta_recuperacion_cuenta ON cuenta_recuperacion(cuenta_id, pista);
CREATE TABLE IF NOT EXISTS sesiones(
  id INTEGER PRIMARY KEY,
  cuenta_id INTEGER NOT NULL REFERENCES cuentas(id) ON DELETE CASCADE,
  token_hash BLOB NOT NULL UNIQUE,
  tipo TEXT NOT NULL,
  canal TEXT NOT NULL,
  metodo TEXT NOT NULL,
  resistente INTEGER NOT NULL DEFAULT 0,
  creada INTEGER NOT NULL,
  ultimo_uso INTEGER NOT NULL,
  vence INTEGER NOT NULL,
  reforzada INTEGER NOT NULL DEFAULT 0,
  reforzada_passkey INTEGER NOT NULL DEFAULT 0,
  dispositivo_id INTEGER REFERENCES dispositivos(id) ON DELETE SET NULL,
  agente TEXT NOT NULL DEFAULT '',
  origen TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS sesiones_cuenta ON sesiones(cuenta_id);
CREATE TABLE IF NOT EXISTS cuenta_accesos(
  id INTEGER PRIMARY KEY,
  cuenta_id INTEGER NOT NULL REFERENCES cuentas(id) ON DELETE CASCADE,
  creado INTEGER NOT NULL,
  resultado TEXT NOT NULL,
  metodo TEXT NOT NULL,
  agente TEXT NOT NULL,
  origen TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS cuenta_accesos_cuenta ON cuenta_accesos(cuenta_id, creado);
CREATE TABLE IF NOT EXISTS identidad_intentos(
  clave BLOB PRIMARY KEY,
  fallos INTEGER NOT NULL,
  ultimo INTEGER NOT NULL
);
-- Roles de la instancia. Sin claves foráneas hacia quien otorga: la auditoría las nombra.
CREATE TABLE IF NOT EXISTS roles_asignados(
  id INTEGER PRIMARY KEY,
  cuenta_id INTEGER NOT NULL REFERENCES cuentas(id) ON DELETE CASCADE,
  rol TEXT NOT NULL,
  alcance TEXT NOT NULL DEFAULT '',
  etiqueta TEXT,
  otorgado_por INTEGER,
  aprobado_por INTEGER,
  creado INTEGER NOT NULL,
  vence INTEGER,
  UNIQUE(cuenta_id, rol, alcance)
);
CREATE TABLE IF NOT EXISTS solicitudes_rol(
  id INTEGER PRIMARY KEY,
  cuenta_id INTEGER NOT NULL REFERENCES cuentas(id) ON DELETE CASCADE,
  rol TEXT NOT NULL,
  alcance TEXT NOT NULL DEFAULT '',
  etiqueta TEXT,
  vence INTEGER,
  pedido_por INTEGER NOT NULL,
  creado INTEGER NOT NULL,
  caduca INTEGER NOT NULL,
  estado TEXT NOT NULL DEFAULT 'pendiente',
  resuelto_por INTEGER,
  resuelto INTEGER
);
CREATE TABLE IF NOT EXISTS invitaciones_admin(
  hash BLOB PRIMARY KEY,
  rol TEXT NOT NULL,
  creada INTEGER NOT NULL,
  vence INTEGER NOT NULL,
  usada INTEGER,
  usada_por INTEGER
);
-- Cargos de la junta: por miembro del grupo (dispositivo), con o sin cuenta.
CREATE TABLE IF NOT EXISTS grupo_cargos(
  miembro_id INTEGER PRIMARY KEY REFERENCES grupo_miembros(id) ON DELETE CASCADE,
  grupo_id INTEGER NOT NULL REFERENCES grupos(id) ON DELETE CASCADE,
  cargo TEXT NOT NULL,
  otorgado_por INTEGER,
  creado INTEGER NOT NULL,
  vence INTEGER
);
CREATE INDEX IF NOT EXISTS grupo_cargos_grupo ON grupo_cargos(grupo_id);
-- Si sale la presidencia, pasa a la secretaría; si no hay, al más antiguo.
-- Reemplaza el disparador de grupos.rs (este esquema corre después).
DROP TRIGGER IF EXISTS grupo_miembros_salida;
CREATE TRIGGER grupo_miembros_salida AFTER DELETE ON grupo_miembros BEGIN
  DELETE FROM grupos WHERE id = OLD.grupo_id
    AND NOT EXISTS (SELECT 1 FROM grupo_miembros WHERE grupo_id = OLD.grupo_id);
  UPDATE grupo_miembros SET admin = 1
   WHERE id = (SELECT m.id FROM grupo_miembros m LEFT JOIN grupo_cargos k ON k.miembro_id = m.id
                WHERE m.grupo_id = OLD.grupo_id ORDER BY (k.cargo = 'secretario') DESC, m.unido, m.id LIMIT 1)
     AND NOT EXISTS (SELECT 1 FROM grupo_miembros WHERE grupo_id = OLD.grupo_id AND admin = 1);
  DELETE FROM grupo_cargos WHERE miembro_id IN (SELECT id FROM grupo_miembros WHERE grupo_id = OLD.grupo_id AND admin = 1);
END;

-- Registro de auditoría: solo se agregan filas.
CREATE TABLE IF NOT EXISTS auditoria(
  id INTEGER PRIMARY KEY,
  creado INTEGER NOT NULL,
  actor INTEGER,
  sesion TEXT NOT NULL,
  accion TEXT NOT NULL,
  objetivo INTEGER,
  detalle TEXT NOT NULL,
  origen TEXT NOT NULL,
  anterior TEXT NOT NULL,
  hash TEXT NOT NULL,
  sello TEXT NOT NULL,
  clave_id TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS auditoria_actor ON auditoria(actor);
CREATE INDEX IF NOT EXISTS auditoria_objetivo ON auditoria(objetivo);
CREATE TRIGGER IF NOT EXISTS auditoria_sin_cambios BEFORE UPDATE ON auditoria
BEGIN SELECT RAISE(ABORT, 'auditoria: solo se agregan filas'); END;
CREATE TRIGGER IF NOT EXISTS auditoria_sin_borrar BEFORE DELETE ON auditoria
BEGIN SELECT RAISE(ABORT, 'auditoria: solo se agregan filas'); END;
