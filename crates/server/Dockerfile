# Сервер совместного просмотра. Собирать из корня репозитория:
#   docker build -f crates/server/Dockerfile -t animebox-server .
FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p animebox-server

FROM alpine:3
COPY --from=build /src/target/release/animebox-server /usr/local/bin/
# Том получит того же владельца, что и папка в образе.
RUN adduser -D -H animebox && install -d -o animebox -m 700 /data
USER animebox
WORKDIR /data
VOLUME /data
EXPOSE 7733
ENTRYPOINT ["animebox-server"]
