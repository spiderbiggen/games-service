FROM gcr.io/distroless/static-debian12 AS application

ARG TARGETPLATFORM

COPY --chmod=0755 "exec/$TARGETPLATFORM" /games-service

EXPOSE 8000
ENTRYPOINT ["/games-service"]
