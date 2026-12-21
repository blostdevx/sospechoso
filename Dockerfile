# Imagen del servidor de SOSpechoso (web incluida en el binario).
FROM rust:1-bookworm AS compilar
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p sospechoso-server

FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && groupadd -g 10001 sospechoso \
 && useradd --system -u 10001 -g 10001 -d /datos sospechoso \
 && mkdir -p /datos
COPY --from=compilar /src/target/release/sospechoso-server /usr/local/bin/
ENV SOSPECHOSO_DIRECCION=0.0.0.0:8080 \
    SOSPECHOSO_DB=/datos/sospechoso.db \
    SOSPECHOSO_FOTOS=/datos/fotos \
    SOSPECHOSO_RESPALDOS=/datos/respaldos \
    SOSPECHOSO_PROXY_CONFIABLE=1
EXPOSE 8080
# El volumen llega con dueño root: se le pasa al usuario sin privilegios y el servidor corre como él.
CMD ["sh", "-c", "chown -R 10001:10001 /datos && exec setpriv --reuid=10001 --regid=10001 --clear-groups sospechoso-server"]
