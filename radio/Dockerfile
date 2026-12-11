FROM python:3.12-slim

WORKDIR /app

COPY requirements.txt .
RUN pip install --no-cache-dir -r requirements.txt

COPY stereo_radio ./stereo_radio

ENV DATA_DIR=/data
VOLUME /data
EXPOSE 8000

CMD ["uvicorn", "--factory", "stereo_radio.main:create_app", "--host", "0.0.0.0", "--port", "8000"]