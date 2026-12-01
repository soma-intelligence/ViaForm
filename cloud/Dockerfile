# Build: docker build -t viaform-cloud .
FROM golang:1.26-alpine AS build
WORKDIR /src
COPY go.mod go.sum ./
RUN go mod download
COPY . .
RUN CGO_ENABLED=0 go build -trimpath -ldflags "-s -w" -o /out/viaform-cloud ./cmd/viaform-cloud \
    && mkdir -p /out/data/blobs

FROM gcr.io/distroless/static-debian12:nonroot
COPY --from=build /out/viaform-cloud /viaform-cloud
# Owned by nonroot so a fresh named volume mounted here is writable.
COPY --from=build --chown=nonroot:nonroot /out/data /data
ENV VIAFORM_CLOUD_ADDR=:8080 \
    VIAFORM_CLOUD_BLOB_DIR=/data/blobs
EXPOSE 8080
USER nonroot
ENTRYPOINT ["/viaform-cloud"]
