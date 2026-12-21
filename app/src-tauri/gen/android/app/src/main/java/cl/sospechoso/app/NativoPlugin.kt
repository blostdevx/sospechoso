package cl.sospechoso.app

import android.Manifest
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.webkit.WebView
import androidx.appcompat.app.AppCompatActivity
import app.tauri.PermissionState
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.unifiedpush.android.connector.UnifiedPush
import java.lang.ref.WeakReference

@InvokeArg
class ArgsDictar {
  var idioma: String? = null
}

@InvokeArg
class ArgsPush {
  var vapid: String? = null
  var distribuidora: String? = null
}

@InvokeArg
class ArgsAjustes {
  var canal: String? = null
}

/**
 * Plugin «nativo» (src/nativo.rs lo registra). La web lo llama con
 * invocar('plugin:nativo|accion_pendiente') y Tauri trae aquí cada comando en
 * lowerCamelCase. La lista de comandos está en build.rs y la capacidad los
 * permite uno por uno.
 *
 * El micrófono se pide solo al tocar «Dictar», nunca al abrir la app.
 */
@TauriPlugin(permissions = [Permission(strings = [Manifest.permission.RECORD_AUDIO], alias = "microfono")])
class NativoPlugin(private val activity: Activity) : Plugin(activity) {
  private var webView: WebView? = null
  private var reconocedor: SpeechRecognizer? = null
  private val principal = Handler(Looper.getMainLooper())

  companion object {
    @Volatile private var actual: WeakReference<NativoPlugin>? = null
    @Volatile private var pendiente: String? = null

    /**
     * Le avisa a la web que hay algo nuevo ("accion" o "push"); nativo.js
     * vuelve a preguntar con accion_pendiente o push_estado. Solo texto fijo:
     * nada de lo que llega de afuera se mete en el JavaScript.
     */
    fun avisarWeb(que: String) {
      if (que != "accion" && que != "push") return
      Handler(Looper.getMainLooper()).post {
        actual?.get()?.webView?.evaluateJavascript(
          "window.dispatchEvent(new CustomEvent('sosp-nativo',{detail:'$que'}))",
          null
        )
      }
    }
  }

  override fun load(webView: WebView) {
    this.webView = webView
    actual = WeakReference(this)
    tomar(activity.intent)
    // El plugin de notificaciones le pone "Default" al canal "default" cada vez
    // que carga; se lo devolvemos al español apenas termina.
    principal.postDelayed({ Canales.crear(activity) }, 1500)
    reRegistrarPush()
  }

  override fun onNewIntent(intent: Intent) {
    if (tomar(intent)) avisarWeb("accion")
  }

  override fun onResume(activity: AppCompatActivity) {
    Canales.crear(activity)
  }

  override fun onPause(activity: AppCompatActivity) {
    reconocedor?.stopListening()
  }

  private fun tomar(intent: Intent?): Boolean {
    val accion = Acciones.desde(intent) ?: return false
    pendiente = accion
    // Para que recargar la página no repita la acción.
    intent?.data = null
    return true
  }

  // ---------- accesos rápidos ----------

  @Command
  fun accionPendiente(invoke: Invoke) {
    val r = JSObject()
    r.put("accion", pendiente)
    pendiente = null
    invoke.resolve(r)
  }

  // ---------- dictado ----------

  @Command
  fun dictar(invoke: Invoke) {
    if (reconocedor != null) {
      invoke.reject("Ya estoy escuchando", "ocupado")
      return
    }
    if (!hayReconocimiento()) {
      invoke.reject("Este teléfono no tiene reconocimiento de voz. Escribe el aviso.", "sin_reconocimiento")
      return
    }
    if (getPermissionState("microfono") != PermissionState.GRANTED) {
      requestPermissionForAlias("microfono", invoke, "microfonoRespondio")
      return
    }
    escuchar(invoke, idiomaDe(invoke), true)
  }

  @PermissionCallback
  private fun microfonoRespondio(invoke: Invoke) {
    if (getPermissionState("microfono") == PermissionState.GRANTED) {
      escuchar(invoke, idiomaDe(invoke), true)
    } else {
      invoke.reject("Sin permiso para usar el micrófono", "sin_permiso")
    }
  }

  @Command
  fun pararDictado(invoke: Invoke) {
    principal.post { reconocedor?.stopListening() }
    invoke.resolve()
  }

  private fun idiomaDe(invoke: Invoke): String {
    val pedido = invoke.parseArgs(ArgsDictar::class.java).idioma
    return if (pedido != null && pedido.matches(Regex("^[a-z]{2}(-[A-Z]{2})?$"))) pedido else "es-CL"
  }

  private fun hayReconocimiento(): Boolean =
    SpeechRecognizer.isRecognitionAvailable(activity) ||
      (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && SpeechRecognizer.isOnDeviceRecognitionAvailable(activity))

  /**
   * Prefiere el reconocimiento en el teléfono (Android 13+), que no manda la
   * voz a ningún lado. Si no hay o no tiene el idioma, usa el servicio de voz
   * del sistema pidiéndole que trabaje sin conexión cuando pueda.
   */
  private fun escuchar(invoke: Invoke, idioma: String, preferirDispositivo: Boolean) {
    principal.post {
      val r: SpeechRecognizer
      val enDispositivo: Boolean
      if (preferirDispositivo && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
        SpeechRecognizer.isOnDeviceRecognitionAvailable(activity)
      ) {
        r = SpeechRecognizer.createOnDeviceSpeechRecognizer(activity)
        enDispositivo = true
      } else {
        r = SpeechRecognizer.createSpeechRecognizer(activity)
        enDispositivo = false
      }
      reconocedor = r
      r.setRecognitionListener(object : RecognitionListener {
        override fun onReadyForSpeech(params: Bundle?) {}
        override fun onBeginningOfSpeech() {}
        override fun onRmsChanged(rmsdB: Float) {}
        override fun onBufferReceived(buffer: ByteArray?) {}
        override fun onEndOfSpeech() {}
        override fun onPartialResults(partialResults: Bundle?) {}
        override fun onEvent(eventType: Int, params: Bundle?) {}

        override fun onResults(results: Bundle?) {
          terminar(r)
          val texto = results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull()?.trim().orEmpty()
          if (texto.isEmpty()) {
            invoke.reject("No te escuché bien. Prueba de nuevo, más cerca del teléfono.", "nada")
          } else {
            invoke.resolve(JSObject().put("texto", texto).put("enDispositivo", enDispositivo))
          }
        }

        override fun onError(error: Int) {
          terminar(r)
          // 12 y 13: el reconocedor del teléfono no tiene el idioma. Se intenta con el del sistema.
          if (enDispositivo && (error == 12 || error == 13)) {
            escuchar(invoke, idioma, false)
            return
          }
          val (mensaje, codigo) = when (error) {
            SpeechRecognizer.ERROR_SPEECH_TIMEOUT, SpeechRecognizer.ERROR_NO_MATCH ->
              "No te escuché bien. Prueba de nuevo, más cerca del teléfono." to "nada"
            SpeechRecognizer.ERROR_NETWORK, SpeechRecognizer.ERROR_NETWORK_TIMEOUT, SpeechRecognizer.ERROR_SERVER, 11 ->
              "El dictado de este teléfono necesita internet. Escribe el aviso o prueba con señal." to "sin_red"
            SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS ->
              "Sin permiso para usar el micrófono" to "sin_permiso"
            SpeechRecognizer.ERROR_RECOGNIZER_BUSY ->
              "El micrófono está ocupado. Prueba en un momento." to "ocupado"
            12, 13 ->
              "El dictado en español no está disponible en este teléfono." to "sin_idioma"
            else ->
              "No se pudo dictar. Escribe el aviso." to "error"
          }
          invoke.reject(mensaje, codigo)
        }
      })
      val pedido = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
        .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
        .putExtra(RecognizerIntent.EXTRA_LANGUAGE, idioma)
        .putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true)
        .putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1)
        .putExtra(RecognizerIntent.EXTRA_CALLING_PACKAGE, activity.packageName)
      r.startListening(pedido)
    }
  }

  private fun terminar(r: SpeechRecognizer) {
    if (reconocedor === r) reconocedor = null
    principal.post { r.destroy() }
  }

  // ---------- alertas con la app cerrada (UnifiedPush) ----------

  @Command
  fun pushEstado(invoke: Invoke) {
    invoke.resolve(estadoPush())
  }

  @Command
  fun pushActivar(invoke: Invoke) {
    val args = invoke.parseArgs(ArgsPush::class.java)
    // La clave VAPID va en base64url sin relleno (87 caracteres); si no calza, se registra sin ella.
    val vapid = args.vapid?.takeIf { it.matches(Regex("^[A-Za-z0-9_-]{80,100}$")) }
    val elegida = args.distribuidora
    principal.post {
      val instaladas = UnifiedPush.getDistributors(activity)
      when {
        elegida != null && elegida in instaladas -> {
          UnifiedPush.saveDistributor(activity, elegida)
          registrar(invoke, vapid)
        }
        instaladas.isEmpty() && UnifiedPush.getAckDistributor(activity) == null ->
          invoke.reject("No hay una app distribuidora de UnifiedPush instalada", "sin_distribuidora")
        else -> UnifiedPush.tryUseCurrentOrDefaultDistributor(activity) { listo ->
          when {
            listo -> registrar(invoke, vapid)
            instaladas.size == 1 -> {
              UnifiedPush.saveDistributor(activity, instaladas[0])
              registrar(invoke, vapid)
            }
            else -> invoke.reject("Elige qué app distribuidora usar", "elegir")
          }
        }
      }
    }
  }

  @Command
  fun pushDesactivar(invoke: Invoke) {
    principal.post {
      try {
        UnifiedPush.unregister(activity)
      } catch (e: Exception) {
        // Si la distribuidora ya no está, no hay nada que desregistrar.
      }
      EstadoPush.desactivar(activity)
      invoke.resolve(estadoPush())
    }
  }

  private fun registrar(invoke: Invoke, vapid: String?) {
    try {
      UnifiedPush.register(activity, messageForDistributor = activity.getString(R.string.app_name), vapid = vapid)
      EstadoPush.activar(activity, vapid)
      // El endpoint llega después a ServicioPush.onNewEndpoint.
      invoke.resolve(estadoPush())
    } catch (e: Exception) {
      invoke.reject("La distribuidora no aceptó el registro", "registro")
    }
  }

  /** La librería pide registrarse de nuevo en cada arranque, por si cambió algo. */
  private fun reRegistrarPush() {
    if (!EstadoPush.activo(activity) || UnifiedPush.getAckDistributor(activity) == null) return
    try {
      UnifiedPush.register(activity, messageForDistributor = activity.getString(R.string.app_name), vapid = EstadoPush.vapid(activity))
    } catch (e: Exception) {
      // Se reintenta en el próximo arranque.
    }
  }

  private fun estadoPush(): JSObject {
    val distribuidoras = JSArray()
    for (paquete in UnifiedPush.getDistributors(activity)) {
      distribuidoras.put(JSObject().put("paquete", paquete).put("nombre", nombreDeApp(paquete)))
    }
    val ack = UnifiedPush.getAckDistributor(activity)
    val r = EstadoPush.comoJson(activity)
    r.put("distribuidoras", distribuidoras)
    r.put("elegida", ack)
    r.put("elegidaNombre", ack?.let { nombreDeApp(it) })
    return r
  }

  @Suppress("DEPRECATION")
  private fun nombreDeApp(paquete: String): String =
    try {
      val pm = activity.packageManager
      pm.getApplicationLabel(pm.getApplicationInfo(paquete, 0)).toString()
    } catch (e: Exception) {
      paquete
    }

  // ---------- ajustes del sistema ----------

  /**
   * Abre los ajustes de notificaciones de la app, o los de un canal. Es la
   * única forma de que Urgencias suene con No molestar: lo decide la persona.
   */
  @Command
  fun abrirAjustes(invoke: Invoke) {
    val canal = invoke.parseArgs(ArgsAjustes::class.java).canal?.takeIf { Canales.existe(it) }
    val paquete = activity.packageName
    val intent = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      if (canal != null) {
        Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
          .putExtra(Settings.EXTRA_APP_PACKAGE, paquete)
          .putExtra(Settings.EXTRA_CHANNEL_ID, canal)
      } else {
        Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, paquete)
      }
    } else {
      Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$paquete"))
    }
    try {
      activity.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
      invoke.resolve()
    } catch (e: ActivityNotFoundException) {
      invoke.reject("No se pudieron abrir los ajustes", "sin_ajustes")
    }
  }
}
