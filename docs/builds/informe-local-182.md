# Informe de la Tarea 182

## 1. Resultado de la suite

Con `ROOT_SIN_PODMAN=1` y `tools/test-seguro.sh`.

| Momento | Verdes | Fallas | Ignorados |
|---|---|---|---|
| Base 26429833 | 4328 (derivado) | no medido | no medido |
| Final | 4329 | 0 | 5 |

- No corrí la suite sobre la base. El valor de la base sale de restar el test nuevo.
- Los dos commits pasaron el hook de pre-commit sin fallas. No hubo reintentos.
- Los tests con podman se saltan. Los corre el orquestador.

## 2. Commits

| Punto | Defecto | Tests vistos en rojo | Commit |
|---|---|---|---|
| 1 | `gasto:` salía con dos decimales | `tests::linea_gasto_imprime_cuatro_decimales` (salía `gasto: 0.00 USD`) | 0d606f6 |
| 2 | Test inestable de entrega | Ninguno: es un arreglo de test | d1419a5 |

## 3. Qué falló o quedó incompleto

- El punto 2 no se probó con podman. Solo compila y se salta. El orquestador lo corre 20 veces.
- No usé `codegraph`. Busqué con `grep -rn`.
- No medí la suite sobre la base.

## 4. El test inestable

- **Qué dependía del tiempo:** el helper `entrega_con` fija `espera_segundos = 1`.
- Root lanza `correr`, duerme ese plazo y mira si el hijo terminó (`src/oracle/entrega.rs`, cerca de la línea 2000).
- Con la máquina cargada, `seq 1 20000; exit 1` tarda más de 1 s en morir.
- Entonces Root no ve el hijo terminado. No crea el hallazgo "no arranca". El `.expect` falla.
- **Qué cambió:** solo ese test usa `espera_segundos = 20`. Un `assert_ne!` comprueba que el reemplazo se aplicó.
- **Por qué sirve:** el plazo de 20 s cubre la carga. Un hijo que muere antes de ese plazo se detecta igual.
- El test sigue probando lo mismo: la cita es `20000`.
- Costo: el test espera 20 s siempre, porque Root duerme el plazo entero.
- Si el hijo tardara más de 20 s, el test seguiría fallando. Es poco probable.

## 5. Preguntas para el planner

1. ¿Conviene subir `espera_segundos` en `entrega_con` para todos los tests de podman? Decisión: no. Cambié solo el test pedido, como manda el brief.
2. ¿Conviene que Root espere el fin del hijo con un evento, y no con `sleep`? Decisión: no toqué producción. El brief lo prohíbe.
