# syntax=docker/dockerfile:1
FROM golang:1.26 AS build
WORKDIR /src
COPY api/ .
RUN go build -o /out/api .

FROM gcr.io/distroless/base-debian12
COPY --from=build /out/api /api
ENV LISTEN=0.0.0.0:8081
EXPOSE 8081
USER nonroot
ENTRYPOINT ["/api"]
