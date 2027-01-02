// Puerta de entrada de SOSpechoso: un WAF (Coraza con las reglas de OWASP) que
// revisa cada pedido antes de pasarlo al servidor.
//
//	sospechoso-waf sospechoso-server
//
// Levanta el servidor que se le indica, lo apaga en orden y termina con él.
//
// Mira la dirección pedida y las cabeceras, nunca el texto de un aviso ni las
// fotos: un vecino puede contar lo que vio con las palabras que quiera, y la
// app ya trata esos textos como datos. Tampoco castiga a la IP de origen: en
// Chile miles de teléfonos comparten una misma.
package main

import (
	"errors"
	"io"
	"log"
	"net/http"
	"net/http/httputil"
	"net/url"
	"os"
	"os/exec"
	"os/signal"
	"strings"
	"syscall"
	"time"

	coreruleset "github.com/corazawaf/coraza-coreruleset/crs/v4"
	"github.com/corazawaf/coraza/v3"
	"github.com/corazawaf/coraza/v3/types"
)

const reglas = `
SecRuleEngine On
SecArgumentsLimit 100
SecRule URI_PARSE_ERROR "@eq 1" "id:1003,phase:1,t:none,log,deny,status:400"
SecRule ARGUMENTS_LIMIT_REACHED "@eq 1" "id:1004,phase:1,t:none,log,deny,status:400"
SecRequestBodyAccess Off
SecResponseBodyAccess Off
SecAuditEngine Off
Include @crs-setup.conf.example
SecAction "id:900200,phase:1,pass,nolog,t:none,setvar:'tx.allowed_methods=GET HEAD POST PUT DELETE OPTIONS'"
SecAction "id:900220,phase:1,pass,nolog,t:none,setvar:'tx.allowed_request_content_type=|application/json| |image/jpeg| |image/png| |image/webp| |application/octet-stream| |text/plain|'"
# Texto libre: la descripción de una foto y el buscador de personas.
SecRule REQUEST_FILENAME "@beginsWith /api/v1/" "id:1001,phase:1,pass,nolog,t:none,ctl:ruleRemoveTargetByTag=OWASP_CRS;ARGS:alt,ctl:ruleRemoveTargetByTag=OWASP_CRS;ARGS:q"
# Las sesiones son texto al azar: no se leen como si fueran un ataque.
SecAction "id:1002,phase:1,pass,nolog,t:none,ctl:ruleRemoveTargetByTag=OWASP_CRS;REQUEST_COOKIES"
Include @owasp_crs/*.conf
`

const mensaje = "Pedido rechazado. Si buscas fallas, bienvenido: las reglas están en /.well-known/security.txt\n"

func env(k, defecto string) string {
	if v := os.Getenv(k); v != "" {
		return v
	}
	return defecto
}

// Solo el número de la regla: ni la IP ni lo que venía en el pedido.
func anotar(r types.MatchedRule) {
	if r.Disruptive() {
		return
	}
	if id := r.Rule().ID(); id < 949000 && id >= 910000 {
		log.Printf("waf: calzó la regla %d", id)
	}
}

func revisar(waf coraza.WAF, r *http.Request) (frenado bool) {
	tx := waf.NewTransaction()
	defer func() {
		tx.ProcessLogging()
		_ = tx.Close()
	}()
	tx.ProcessConnection("127.0.0.1", 0, "127.0.0.1", 0)
	tx.ProcessURI(r.URL.RequestURI(), r.Method, r.Proto)
	for k, vs := range r.Header {
		for _, v := range vs {
			tx.AddRequestHeader(k, v)
		}
	}
	tx.AddRequestHeader("Host", r.Host)
	tx.SetServerName(r.Host)
	if tx.ProcessRequestHeaders() != nil {
		return true
	}
	it, err := tx.ProcessRequestBody()
	return it != nil || err != nil
}

func proteger(waf coraza.WAF, destino *url.URL) http.Handler {
	proxy := &httputil.ReverseProxy{
		Rewrite: func(p *httputil.ProxyRequest) {
			p.SetURL(destino)
			p.Out.Host = p.In.Host
			// El servidor decide en qué cabecera confiar: se le pasan tal como llegaron.
			for _, k := range []string{"Forwarded", "X-Forwarded-For", "X-Forwarded-Host", "X-Forwarded-Proto"} {
				if v, hay := p.In.Header[k]; hay {
					p.Out.Header[k] = v
				}
			}
		},
		ErrorHandler: func(w http.ResponseWriter, _ *http.Request, err error) {
			var grande *http.MaxBytesError
			if errors.As(err, &grande) {
				w.WriteHeader(http.StatusRequestEntityTooLarge)
				return
			}
			w.Header().Set("Retry-After", "3")
			w.WriteHeader(http.StatusBadGateway)
		},
		ErrorLog: log.New(io.Discard, "", 0),
	}
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if revisar(waf, r) {
			h := w.Header()
			h.Set("Content-Type", "text/plain; charset=utf-8")
			h.Set("Cache-Control", "no-store")
			h.Set("X-Content-Type-Options", "nosniff")
			h.Set("Content-Security-Policy", "default-src 'none'")
			w.WriteHeader(http.StatusForbidden)
			_, _ = io.WriteString(w, mensaje)
			return
		}
		proxy.ServeHTTP(w, r)
	})
}

func crear() (coraza.WAF, error) {
	return coraza.NewWAF(coraza.NewWAFConfig().WithRootFS(coreruleset.FS).WithDirectives(reglas).WithErrorCallback(anotar))
}

func main() {
	log.SetFlags(0)
	if len(os.Args) < 2 {
		log.Fatal("uso: sospechoso-waf <servidor> [argumentos]")
	}
	interna := env("SOSPECHOSO_WAF_INTERNA", "127.0.0.1:8081")
	waf, err := crear()
	if err != nil {
		log.Fatalf("waf: %v", err)
	}
	hijo := exec.Command(os.Args[1], os.Args[2:]...)
	hijo.Stdout, hijo.Stderr = os.Stdout, os.Stderr
	hijo.Env = append(os.Environ(), "SOSPECHOSO_DIRECCION="+interna)
	if err := hijo.Start(); err != nil {
		log.Fatalf("waf: %v", err)
	}
	senales := make(chan os.Signal, 2)
	signal.Notify(senales, syscall.SIGTERM, syscall.SIGINT)
	go func() {
		for s := range senales {
			_ = hijo.Process.Signal(s)
		}
	}()
	srv := &http.Server{
		Addr:              env("SOSPECHOSO_DIRECCION", "0.0.0.0:8080"),
		Handler:           proteger(waf, &url.URL{Scheme: "http", Host: interna}),
		ReadHeaderTimeout: 10 * time.Second,
		IdleTimeout:       90 * time.Second,
		MaxHeaderBytes:    32 << 10,
		ErrorLog:          log.New(io.Discard, "", 0),
	}
	go func() {
		log.Printf("waf: cuidando la entrada en %s", srv.Addr)
		if err := srv.ListenAndServe(); err != nil {
			log.Printf("waf: %s", strings.TrimSpace(err.Error()))
			_ = hijo.Process.Signal(syscall.SIGTERM)
		}
	}()
	_ = hijo.Wait()
	// Si lo mató una señal no hay código: cuenta como caída, para que lo levanten de nuevo.
	if c := hijo.ProcessState.ExitCode(); c >= 0 {
		os.Exit(c)
	}
	os.Exit(1)
}
