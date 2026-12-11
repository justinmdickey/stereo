# syntax=docker/dockerfile:1
# Build context: stats/ . The test stage runs the suite on every build; the final image copies a marker out of it,
# so a failing test fails the image build (and therefore the push).
FROM python:3.12-slim AS test
WORKDIR /app
COPY requirements.txt requirements-dev.txt ./
RUN pip install --no-cache-dir -r requirements-dev.txt
COPY stereo_stats ./stereo_stats
COPY tests ./tests
RUN python -m pytest -q tests && touch /tests-passed

FROM python:3.12-slim
WORKDIR /app
COPY requirements.txt .
RUN pip install --no-cache-dir -r requirements.txt && useradd --uid 1000 --create-home stats && mkdir /data && chown 1000:1000 /data
COPY stereo_stats ./stereo_stats
COPY --from=test /tests-passed /tmp/tests-passed
USER 1000
ENV DATA_DIR=/data STATS_TZ=America/New_York
VOLUME /data
EXPOSE 8000
# STATS_TOKEN comes from the environment (a Secret in k8s); never baked in.
# Backfill from inside the pod: python -m stereo_stats import spotify /tmp/export.zip --user NAME
CMD ["uvicorn", "--factory", "stereo_stats.app:create_app", "--host", "0.0.0.0", "--port", "8000"]
