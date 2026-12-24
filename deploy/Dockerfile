# Only takes in the program, which deploy.sh has built before. It is static and contains the pages and the
# time zones, so nothing else is needed.
FROM scratch
ARG VERSION
LABEL org.opencontainers.image.title=nichikon-server org.opencontainers.image.revision=$VERSION
COPY --chmod=0555 nichikon-server /nichikon-server
USER 65532:65532
ENV LISTEN_ADDR=0.0.0.0:8080
EXPOSE 8080
# Fails without the database too. Docker only shows that, it does not restart the container for it.
HEALTHCHECK --interval=30s --timeout=10s --retries=3 --start-period=2m --start-interval=2s \
    CMD ["/nichikon-server", "healthcheck"]
ENTRYPOINT ["/nichikon-server"]
