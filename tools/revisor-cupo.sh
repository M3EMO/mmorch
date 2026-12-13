#!/usr/bin/env bash
# Responde los pedidos del camino por cupo del revisor (Tarea 195, parte 4).
# Uso: tools/revisor-cupo.sh <dir>
# Para cada <dir>/pedidos/<clave>.json sin <dir>/respuestas/<clave>.txt llama a `claude -p`, de a uno y en
# orden alfabético, y escribe el campo `result` como respuesta. Un fallo se reintenta dos veces más; si sigue,
# la clave va a <dir>/fallos.txt. Sale con 0 si no queda ningún pedido sin respuesta, con 1 si queda alguno,
# y con 2 si falta el argumento o la carpeta no existe.
set -u

if [ "$#" -ne 1 ]; then
    echo "uso: revisor-cupo.sh <dir>" >&2
    exit 2
fi
if [ ! -d "$1" ]; then
    echo "revisor-cupo: no existe la carpeta $1" >&2
    exit 2
fi
# Ruta absoluta: el claude corre en <dir>/vacio, así que las demás rutas no pueden ser relativas.
dir="$(cd "$1" && pwd)"

mkdir -p "$dir/pedidos" "$dir/respuestas" "$dir/vacio" "$dir/tmp"
# Temporales dentro de <dir>, no en /tmp. Se borran al salir, pase lo que pase.
tmp="$(mktemp -d "$dir/tmp/corrida.XXXXXX")"
trap 'rm -rf -- "$tmp"; rmdir -- "$dir/tmp" 2>/dev/null' EXIT

# Fallos de esta corrida: se trunca al empezar, así siempre existe.
: > "$dir/fallos.txt"

# Imprime el campo $2 del pedido $1, sin salto de línea final. Sale con 1 si falta o no es texto.
campo_de_pedido() {
    python3 -I -c 'import json, sys
try:
    with open(sys.argv[1], encoding="utf-8") as f:
        pedido = json.load(f)
except ValueError:
    sys.exit(1)
valor = pedido.get(sys.argv[2]) if isinstance(pedido, dict) else None
if not isinstance(valor, str):
    sys.exit(1)
sys.stdout.write(valor)' "$1" "$2"
}

# Imprime el campo `result` de la salida JSON de claude $1, sin salto final. Sale con 1 si no es texto.
resultado_de_claude() {
    python3 -I -c 'import json, sys
try:
    with open(sys.argv[1], encoding="utf-8") as f:
        datos = json.load(f)
except ValueError:
    sys.exit(1)
resultado = datos.get("result") if isinstance(datos, dict) else None
if not isinstance(resultado, str) or datos.get("is_error") is True:
    sys.exit(1)
sys.stdout.write(resultado)' "$1"
}

# Responde el pedido $1 (la ruta del JSON). Hasta tres intentos. Devuelve 0 si escribió la respuesta.
responder() {
    local pedido="$1" clave="$2" sistema modelo temporal intento
    # El usuario va por stdin desde su archivo: no pasa por $(...), que pierde saltos de línea finales.
    if ! campo_de_pedido "$pedido" usuario > "$tmp/usuario"; then
        return 1
    fi
    if ! campo_de_pedido "$pedido" modelo > "$tmp/modelo"; then
        return 1
    fi
    if ! campo_de_pedido "$pedido" sistema > "$tmp/sistema"; then
        return 1
    fi
    # $(cat) pierde los saltos finales: se agrega una x y se quita después.
    sistema="$(cat "$tmp/sistema"; printf x)"
    sistema="${sistema%x}"
    modelo="$(cat "$tmp/modelo")"

    temporal="$(mktemp "$dir/respuestas/.$clave.XXXXXX")" || return 1
    for intento in 1 2 3; do
        # El cd es solo para esta llamada, en subshell.
        if (cd "$dir/vacio" && claude -p \
                --system-prompt "$sistema" \
                --model "$modelo" \
                --output-format json \
                --max-turns 1 \
                --strict-mcp-config \
                --tools "" < "$tmp/usuario" > "$tmp/salida") \
            && resultado_de_claude "$tmp/salida" > "$temporal" \
            && mv -f -- "$temporal" "$dir/respuestas/$clave.txt"; then
            return 0
        fi
        echo "revisor-cupo: $clave: intento $intento fallido" >&2
    done
    rm -f -- "$temporal"
    return 1
}

total=0
for pedido in "$dir"/pedidos/*.json; do
    # Sin coincidencias, el patrón queda literal: se saltea.
    [ -f "$pedido" ] || continue
    clave="$(basename "$pedido" .json)"
    total=$((total + 1))
    if [ -f "$dir/respuestas/$clave.txt" ]; then
        echo "revisor-cupo: $clave: ya tiene respuesta" >&2
        continue
    fi
    if responder "$pedido" "$clave"; then
        echo "revisor-cupo: $clave: respondido" >&2
    else
        echo "revisor-cupo: $clave: FALLÓ tras 3 intentos" >&2
        echo "$clave" >> "$dir/fallos.txt"
    fi
done

# Balance final: cuenta los pedidos que siguen sin respuesta, no solo los fallos de esta corrida.
pendientes=0
for pedido in "$dir"/pedidos/*.json; do
    [ -f "$pedido" ] || continue
    if [ ! -f "$dir/respuestas/$(basename "$pedido" .json).txt" ]; then
        pendientes=$((pendientes + 1))
    fi
done
if [ "$pendientes" -ne 0 ]; then
    echo "revisor-cupo: quedan $pendientes pedidos sin respuesta de $total" >&2
    exit 1
fi
exit 0
