FROM codeagent-desktop-local:1.99.1
USER root
RUN DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=2 -y install --no-install-recommends openssh-server && mkdir -p /run/sshd && useradd -m -s /bin/sh -p '*' project
COPY server.py /opt/codeagent-test.py
ENTRYPOINT ["python3","-I","-B","/opt/codeagent-test.py"]
