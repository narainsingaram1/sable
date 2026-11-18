FROM python:3.13-slim
WORKDIR /agent
COPY agent/pyproject.toml ./
COPY agent/sable_agent ./sable_agent
RUN pip install --no-cache-dir .
ENTRYPOINT ["sable-bench"]
