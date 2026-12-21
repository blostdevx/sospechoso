package cl.sospechoso.app

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri

/**
 * Accesos rápidos: el widget, el mosaico de Ajustes rápidos y los atajos del
 * ícono abren MainActivity con sospechoso://accion/<accion>. NativoPlugin la
 * guarda y la web la pide con accion_pendiente (web/modulos/nativo.js), que
 * hace lo mismo que los enlaces #sos, #avisar y #llegue.
 *
 * No hay intent-filter para este esquema: un navegador no puede abrirlo. Otra
 * app sí podría lanzar MainActivity con él (la actividad es pública para el
 * lanzador), pero solo llevaría a la hoja SOS, a Avisar o a Llegué bien: nada
 * se llama ni se envía sin que la persona toque.
 */
object Acciones {
  val PERMITIDAS = setOf("sos", "avisar", "llegue")

  fun uri(accion: String): Uri = Uri.parse("sospechoso://accion/$accion")

  /** La acción del intent, si es una de las permitidas. */
  fun desde(intent: Intent?): String? {
    val datos = intent?.data ?: return null
    if (datos.scheme != "sospechoso" || datos.host != "accion") return null
    val accion = datos.pathSegments.singleOrNull() ?: return null
    return if (accion in PERMITIDAS) accion else null
  }

  fun intent(contexto: Context, accion: String): Intent =
    Intent(contexto, MainActivity::class.java)
      .setAction(Intent.ACTION_VIEW)
      .setData(uri(accion))
      .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)

  fun pendiente(contexto: Context, accion: String): PendingIntent =
    PendingIntent.getActivity(
      contexto,
      PERMITIDAS.indexOf(accion) + 1,
      intent(contexto, accion),
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
    )
}
