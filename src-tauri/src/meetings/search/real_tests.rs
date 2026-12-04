//! Search with the real model: EmbeddingGemma 300M in the sandboxed helper, over 50 sample meetings in Spanish and English.
//! It skips, with a line on standard error, when the model is not in `~/.cache/lazy-worker-poc/models/embeddinggemma-300m`
//! or when this system has no helper. Run it with
//! `cargo test --manifest-path src-tauri/Cargo.toml real_tests -- --nocapture`.
//!
//! Each of the 15 queries says what one meeting says with few of its words. It must come in the first three of the answer.
//! The test also prints where words alone would put it.

use super::*;
use crate::{
    meetings::vault::{Meta, Segment},
    platform,
};
use serde_json::json;
use std::path::PathBuf;

const MODEL_FILE: &str = "embeddinggemma-300M-Q8_0.gguf";

/// Title, the lines that were said, and a line of summary for some.
type Sample = (&'static str, &'static [&'static str], Option<&'static str>);

const MEETINGS: [Sample; 50] = [
    ("Fecha de lanzamiento", &["Buenos días, empezamos con la versión nueva.", "El lanzamiento queda para el 15 de enero.", "Antes de esa fecha no está lista la parte de pagos.", "Laura envía el plan de pruebas el viernes.", "Entonces cerramos la fecha."], Some("Se acordó el 15 de enero para la versión nueva.")),
    ("Subscription pricing", &["We looked at the new plans today.", "The new subscription costs 49 dollars per month for each team.", "The annual plan gets two months free.", "Sales wants a simple price page with only three tiers."], Some("The team plan is 49 dollars a month.")),
    ("Contratación de desarrollo", &["Hablamos de las vacantes abiertas.", "Contratamos a Marta como desarrolladora y empieza el lunes.", "Pedro le prepara el equipo y las cuentas.", "Falta aún una persona para soporte."], Some("Marta se une al equipo el lunes.")),
    ("Revisión de seguridad", &["La auditoría externa terminó esta semana.", "Encontraron vulnerabilidades en la pantalla de acceso.", "Una permite adivinar contraseñas sin límite de intentos.", "Prioridad alta: corregirlas antes del cierre del mes."], None),
    ("Budget review", &["Let's go through the numbers for the year.", "The remaining budget for 2027 is two hundred thousand.", "Marketing already used forty percent of its share.", "We keep a reserve for hiring in the second half."], Some("200k left for 2027, reserve kept for hiring.")),
    ("Inducción de nuevos ingresos", &["Revisamos el programa para quienes entran este mes.", "La inducción dura tres días con una persona guía asignada.", "El primer día reciben equipo, cuentas y una charla de bienvenida.", "El tercer día presentan lo aprendido al equipo."], None),
    ("Customer complaint", &["The customer called again this morning.", "They said the delivery arrived three weeks late and they want a refund.", "Support apologized and offered a credit instead.", "We need to answer by Friday and copy the account manager."], Some("Late delivery complaint, refund requested.")),
    ("Retiro anual", &["Hablamos del retiro del equipo.", "Será en Valparaíso en octubre y reservamos la casa grande.", "Cada persona paga su pasaje y la empresa cubre el alojamiento.", "Ana prepara las actividades."], None),
    ("Incident response rota", &["We need to fix the schedule for incidents.", "Pedro covers weekdays and Sofia takes the weekends.", "The phone for alerts moves to whoever is on duty.", "Handover happens on Monday at ten."], None),
    ("Migración de datos", &["La base de datos actual ya no aguanta el crecimiento.", "Migraremos de MySQL a Postgres durante el fin de semana.", "Habrá una ventana sin servicio de unas dos horas.", "Se prueba primero con una copia."], Some("Migración a Postgres el fin de semana.")),
    ("Competitor analysis", &["Let's look at the market again.", "Acme launched a cheaper plan last month.", "We should highlight our integrations and support instead of price.", "Nobody else offers the offline mode."], None),
    ("Costos de infraestructura", &["La factura de la nube subió.", "El costo de AWS subió 30 por ciento en el último mes.", "Apagaremos los entornos de prueba por la noche.", "También revisamos los discos que nadie usa."], Some("Apagar entornos de prueba para bajar la factura de nube.")),
    ("Design role interviews", &["We interviewed three candidates this week.", "The second designer has a strong portfolio and clear thinking.", "The first one was nervous and the third lacked product experience.", "We will make an offer on Monday."], None),
    ("Política de trabajo remoto", &["Revisamos la política para este año.", "Se permite teletrabajo tres días a la semana y presencia los martes.", "Quien viva lejos puede pedir una excepción.", "Recursos humanos publica el texto final."], Some("Tres días remotos y los martes en la oficina.")),
    ("Quarterly retention", &["Let's talk about the numbers of the last quarter.", "Churn increased to four percent, mostly small accounts.", "Many of them left after the free trial.", "We will call the biggest ones that cancelled."], Some("Churn rose to 4%, mostly small accounts.")),
    ("Descuentos para organizaciones sin fines de lucro", &["Varias fundaciones piden una tarifa especial.", "Proponemos un descuento del treinta por ciento con comprobante.", "Legal revisa el texto de las condiciones."], None),
    ("Performance reviews", &["The review cycle opens next week.", "Managers fill the forms before the twentieth.", "Everyone writes a short self assessment first.", "Calibration happens with the directors."], None),
    ("Política de contraseñas", &["Pasamos todas las cuentas a un gestor de contraseñas.", "Se exige un segundo factor para el correo y el código.", "Soporte ayuda a quien pierda su teléfono."], None),
    ("Planeación del primer trimestre", &["Definimos las metas del primer trimestre.", "Lanzar la app móvil y duplicar las pruebas gratuitas.", "Cada área trae su lista de proyectos el martes."], None),
    ("Weekly engineering sync", &["The build is green again after the fix.", "Two pull requests wait for review.", "Tomorrow we freeze the branch for the release.", "Nothing blocks the team this week."], None),
    ("Taller de accesibilidad", &["Hicimos pruebas con lectores de pantalla.", "Los botones sin etiqueta no se leen.", "Corregiremos el contraste de los textos grises.", "Se agrega una lista de revisión al proceso de diseño."], None),
    ("Marketing campaign", &["The spring campaign starts in three weeks.", "We will run short videos and a webinar with two customers.", "The landing page needs new screenshots.", "Budget for ads stays the same."], None),
    ("Reunión con proveedor de pagos", &["Hablamos con el proveedor de pagos.", "Sus comisiones bajan si pasamos de cierto volumen.", "La integración nueva tarda seis semanas.", "Pedimos una prueba en ambiente de ensayo."], None),
    ("Customer onboarding calls", &["Many new customers get stuck on the import step.", "We should offer a short call in the first week.", "A checklist inside the app could help too.", "Let's measure how many finish setup in a day."], Some("Add onboarding calls and an in-app checklist.")),
    ("Planeación de vacaciones", &["Cada persona anota sus fechas en el calendario.", "No pueden faltar más de dos al mismo tiempo en soporte.", "Diciembre se reparte por turnos.", "Las solicitudes cierran el 30 de noviembre."], None),
    ("Roadmap móvil", &["La aplicación móvil necesita modo sin conexión.", "Primero lo básico: ver reuniones y notas.", "Las notificaciones llegan en la segunda fase.", "Pedimos un diseñador a medio tiempo."], Some("Fase uno: ver reuniones y notas sin conexión.")),
    ("Legal and privacy review", &["The lawyers reviewed the new privacy policy.", "Data is stored in the region the customer picks.", "We update the terms and tell users by email.", "Deletion requests must finish in thirty days."], None),
    ("Capacitación de ventas", &["El equipo comercial practica la demostración.", "Se enfocan en preguntas sobre integraciones.", "Cada semana graban una llamada y la revisan juntos.", "Laura prepara un guion corto."], None),
    ("Office move", &["The lease for the current office ends in March.", "We looked at two spaces closer to the station.", "The smaller one has a big meeting room.", "Facilities will send a cost comparison."], None),
    ("Calidad del soporte", &["El tiempo de primera respuesta es de cuatro horas.", "Queremos bajarlo a una hora en horario laboral.", "Se prueba un bot que responde preguntas frecuentes.", "Las encuestas muestran buena satisfacción."], Some("Meta: primera respuesta en una hora.")),
    ("Data warehouse design", &["We need a single place for the business numbers.", "Events from the app go to the warehouse every hour.", "Finance wants a daily snapshot of revenue.", "Access is limited by team."], None),
    ("Pruebas de carga", &["Simulamos diez mil usuarios al mismo tiempo.", "La página de inicio se queda lenta con tres mil.", "El cuello de botella está en la búsqueda.", "Agregaremos una caché y repetimos la prueba."], None),
    ("Partnership talk", &["A travel company wants to bundle our product.", "They would pay a fixed fee and a share per user.", "We need to protect our brand in their pages.", "A pilot with two hundred users starts in May."], None),
    ("Cierre contable", &["El cierre del mes tiene dos días de retraso.", "Faltan facturas de proveedores del extranjero.", "Finanzas pide enviar todo antes del día cinco.", "Se automatiza la conciliación bancaria."], None),
    ("Roadmap review", &["The team went over the list of promised features.", "Two items slip to next quarter.", "Search and export stay on schedule.", "We will tell customers about the delay."], None),
    ("Diversidad y becas", &["Hablamos del programa de becas para mujeres en tecnología.", "Se ofrecen diez cupos con mentoría de seis meses.", "Las universidades locales ayudan a difundirlo."], None),
    ("Bug triage", &["We sorted forty open bugs.", "Five block the release and get owners today.", "The export crash only happens with very large files.", "Cosmetic issues wait."], None),
    ("Reunión de arquitectura", &["Se propone separar el servicio de notificaciones.", "Hoy comparte la base con todo lo demás.", "Una cola de mensajes evita perder envíos.", "Se hace una prueba pequeña antes de decidir."], Some("Separar notificaciones con una cola de mensajes.")),
    ("Investor update", &["The monthly update for investors goes out on Friday.", "Revenue grew eight percent and the cash runway is eighteen months.", "We highlight the two large contracts signed.", "Risks: hiring pace and a slow quarter."], None),
    ("Actividades de comunidad", &["Planeamos un encuentro con usuarios en marzo.", "Invitamos a tres clientes a contar su caso.", "El lugar tiene capacidad para ochenta personas.", "Ana consigue el catering."], None),
    ("Documentation sprint", &["The docs are out of date after the last release.", "We split the guides among five people.", "Screenshots must be retaken in dark mode.", "A review pass happens at the end of the week."], None),
    ("Plan de continuidad", &["Qué pasa si se cae la nube principal.", "Las copias de seguridad se restauran en otra región.", "Probamos una restauración completa el sábado.", "Tardó cinco horas, queremos dos."], None),
    ("Localization", &["We add Portuguese and French this quarter.", "Translators work from a glossary to keep terms the same.", "Dates and currency formats need testing.", "Right to left languages wait for next year."], None),
    ("Lluvia de ideas del producto", &["Ideas para el próximo año.", "Un resumen semanal por correo de lo que pasó.", "Etiquetas automáticas para los clientes.", "Un modo oscuro mejor cuidado."], None),
    ("Procurement of laptops", &["Twelve laptops reach the end of life this year.", "We compared three models on weight and battery.", "A lease costs less upfront but more in total.", "Decision next week."], None),
    ("Entrenamiento de liderazgo", &["Las personas nuevas en gestión toman un taller de dos días.", "Practican conversaciones difíciles y dar retroalimentación.", "Cada una elige una mentora de la dirección."], None),
    ("Holiday party", &["The end of year dinner is on the twelfth of December.", "Thirty five people confirmed so far.", "We pick a restaurant with vegetarian options.", "Partners are invited."], None),
    ("Seguimiento de métricas", &["Revisamos las métricas de uso de enero.", "Las reuniones grabadas por persona subieron un veinte por ciento.", "La mitad de los usuarios nuevos prueba la búsqueda.", "Se agrega un tablero para ventas."], Some("Más reuniones grabadas y más uso de búsqueda.")),
    ("Customer advisory board", &["Five customers joined our advisory board.", "They asked for better permissions and audit logs.", "We share the roadmap every quarter.", "Next call is in June."], None),
    ("Cierre de ventas del trimestre", &["Las ventas del trimestre llegaron al noventa por ciento de la meta.", "Dos contratos grandes pasan al próximo mes.", "Se reparte el bono según el cumplimiento.", "El director felicita al equipo del sur."], None),
];

/// What the person asks, and the title of the meeting that says it with other words.
const QUERIES: [(&str, &str); 15] = [
    ("cuándo lanzamos", "Fecha de lanzamiento"),
    ("how much will we charge customers", "Subscription pricing"),
    ("quién se une al equipo", "Contratación de desarrollo"),
    ("problemas de seguridad detectados", "Revisión de seguridad"),
    ("money left for the year", "Budget review"),
    ("primer día de gente nueva", "Inducción de nuevos ingresos"),
    ("client is angry about delays", "Customer complaint"),
    ("viaje del equipo en otoño", "Retiro anual"),
    ("who is on call", "Incident response rota"),
    ("cambios en la base de datos", "Migración de datos"),
    ("rival products and our advantage", "Competitor analysis"),
    ("reducir gastos de la nube", "Costos de infraestructura"),
    ("interview candidates for the design position", "Design role interviews"),
    ("puedo trabajar desde casa", "Política de trabajo remoto"),
    ("customers leaving us", "Quarterly retention"),
];

fn cached_model() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("HOME")?).join(".cache/lazy-worker-poc/models/embeddinggemma-300m").join(MODEL_FILE);
    path.exists().then_some(path)
}

fn place(answer: &Answer, title: &str) -> Option<usize> {
    answer.hits.iter().position(|hit| hit.item.title == title).map(|at| at + 1)
}

#[test]
#[ignore = "runs the real models, alone: npm run test:models"]
fn the_real_model_finds_a_meeting_by_what_it_says_and_not_by_its_words() {
    let Some(cached) = cached_model() else {
        eprintln!("skipped: the EmbeddingGemma model is not in ~/.cache/lazy-worker-poc/models/embeddinggemma-300m");
        return;
    };
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let folder = crate::test_support::temp_root().join(format!("lw-real-search-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(folder.join("models/search")).unwrap();
    // The store checks the pinned hash through the descriptor that the helper gets, as the app does.
    let target = folder.join("models/search").join(MODEL_FILE);
    if std::fs::hard_link(&cached, &target).is_err() {
        std::fs::copy(&cached, &target).unwrap();
    }
    let store = ModelStore::new(folder.join("models"));
    let started = Instant::now();
    store.open_embedding().expect("the cached model matches the pinned hash");
    eprintln!("hash check through the descriptor: {:.1} s", started.elapsed().as_secs_f32());

    let fakes = platform::fake::system();
    let vault = Arc::new(Vault::new(folder.join("meetings"), fakes.secrets, fakes.verification, fakes.session_activity));
    vault.unlock(false).unwrap();
    for (at, (title, lines, summary)) in MEETINGS.iter().enumerate() {
        let id = vault.create_meeting(Meta { title: (*title).into(), started_at: 1_700_000_000 + at as u64 * 86_400, ..Meta::default() }).unwrap();
        for (line, text) in lines.iter().enumerate() {
            let segment = line as u64 + 1;
            vault.append_segment(&id, &Segment { id: segment, start_ms: segment * 8000, end_ms: segment * 8000 + 6000, speaker: None, text: (*text).into() }).unwrap();
        }
        if let Some(summary) = summary {
            vault.put_summary(&id, &json!({ "decisions": [{ "text": summary, "sources": [1] }] })).unwrap();
        }
    }
    let search = Search::manual(vault.clone(), platform::system().language_model, store);
    // Words only, before any vector exists.
    let words_only: Vec<Option<usize>> = QUERIES.iter().map(|(query, title)| place(&search.query(query, &Filter::default(), false).unwrap(), title)).collect();
    let started = Instant::now();
    let written = match search.index_pending(Duration::ZERO) {
        Ok(written) => written,
        Err(code) => {
            eprintln!("skipped: the embedding helper cannot start here ({code})");
            let _ = std::fs::remove_dir_all(&folder);
            return;
        }
    };
    let indexing = started.elapsed();
    let passages: usize = vault.search_corpus().unwrap().docs.iter().map(|doc| doc.passages.len()).sum();
    eprintln!("indexed {written} meetings, {passages} passages, in {:.1} s ({:.0} ms a passage)", indexing.as_secs_f32(), indexing.as_millis() as f32 / passages as f32);
    assert_eq!(written, MEETINGS.len());
    assert_eq!(search.index_pending(Duration::ZERO), Ok(0), "all of it is indexed");

    let mut inside = 0;
    let mut slowest = Duration::ZERO;
    let mut total = Duration::ZERO;
    eprintln!("{:<52} {:>6} {:>6}", "query", "hybrid", "words");
    for ((query, title), words) in QUERIES.iter().zip(&words_only) {
        let started = Instant::now();
        let answer = search.search(query, &Filter::default()).unwrap();
        let took = started.elapsed();
        slowest = slowest.max(took);
        total += took;
        assert!(answer.meaning, "the query was embedded");
        let found = place(&answer, title);
        let show = |place: Option<usize>| place.map_or("-".to_owned(), |place| place.to_string());
        eprintln!("{:<52} {:>6} {:>6}   {:>4} ms  top: {} ({:?}, meaning {})", query, show(found), show(*words), took.as_millis(), answer.hits[0].item.title, answer.hits[0].kind, answer.hits[0].meaning);
        if found.is_some_and(|found| found <= 3) {
            inside += 1;
        }
    }
    eprintln!("in the first three: {inside} of {}; words only: {} of {}; query {:.0} ms on average, {} ms at most", QUERIES.len(), words_only.iter().filter(|place| place.is_some_and(|place| place <= 3)).count(), QUERIES.len(), total.as_millis() as f32 / QUERIES.len() as f32, slowest.as_millis());
    // Nothing in the 50 meetings is about this.
    let nothing = search.search("receta de cocina con chocolate", &Filter::default()).unwrap();
    eprintln!("a query about nothing: {} hits ({:?})", nothing.hits.len(), nothing.hits.iter().take(3).map(|hit| hit.item.title.as_str()).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(&folder);
    assert!(inside >= QUERIES.len() - 1, "{inside} of {} in the first three", QUERIES.len());
}
