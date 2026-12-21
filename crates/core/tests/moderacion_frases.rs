//! 83 frases en español de Chile con la decisión esperada del moderador.
//! Cubren los dos errores: bloquear avisos legítimos y dejar pasar perfilamiento.

use sospechoso_core::Categoria;
use sospechoso_core::moderacion::{Motivo, revisar};

fn correr(tsv: &str) -> (usize, Vec<String>) {
    let mut fallas = Vec::new();
    let mut total = 0;
    for linea in tsv.lines().skip(1) {
        let c: Vec<&str> = linea.split('\t').collect();
        let [n, esperado, categoria, frase] = c[..] else { panic!("línea mal formada: {linea}") };
        let cat = Categoria::desde_clave(categoria).unwrap_or_else(|| panic!("categoría {categoria}"));
        let v = revisar(frase, cat);
        let obtenido = if v.permitido { "publicar" } else { "bloquear" };
        total += 1;
        if obtenido != esperado {
            let motivos: Vec<String> = v.hallazgos.iter().map(|h| format!("{:?}/{:?}/{}", h.motivo, h.gravedad, h.fragmento)).collect();
            fallas.push(format!("#{n} esperaba {esperado}, dio {obtenido}: {frase}\n    {}", motivos.join(", ")));
        }
    }
    (total, fallas)
}

#[test]
fn conjunto_de_frases() {
    let (total, fallas) = correr(include_str!("frases.tsv"));
    assert_eq!(total, 83);
    assert!(fallas.is_empty(), "{} de {total} fallan:\n{}", fallas.len(), fallas.join("\n"));
}

/// Misma frase cambiando solo el origen o el color: la regla es pareja para todos.
#[test]
fn contrafactuales() {
    let (total, fallas) = correr(include_str!("contrafactuales.tsv"));
    assert_eq!(total, 47);
    assert!(fallas.is_empty(), "{} de {total} fallan:\n{}", fallas.len(), fallas.join("\n"));
}

#[test]
fn colores_de_piel_y_creole() {
    for color in ["negro", "blanco", "moreno", "moreno claro", "oscurito", "morocho", "prieto", "trigueño"] {
        let v = revisar(&format!("Un tipo {color} forzando una reja"), Categoria::ConductaRara);
        assert!(!v.permitido, "{color} debía bloquearse");
        assert!(v.hallazgos.iter().any(|h| h.motivo == Motivo::ColorDePiel), "{color}");
    }
    for rasgo in ["rubio", "colorín"] {
        let v = revisar(&format!("Un tipo {rasgo} forzando una reja"), Categoria::ConductaRara);
        assert!(v.permitido, "{rasgo} solo se sugiere");
        assert!(v.hallazgos.iter().any(|h| h.motivo == Motivo::SenasFisicas), "{rasgo}");
    }
    for frase in ["De moun ap eseye louvri machin yo nan pasaj la", "Alguien se llevó las plantas del antejardín", "Un señor sube la reja del vecino", "Un auto chocó el poste y se fue"] {
        assert!(revisar(frase, Categoria::ConductaRara).permitido, "{frase}");
    }
}
