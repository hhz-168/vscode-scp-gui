FROM alpine:3.20
RUN apk add --no-cache openssh openssh-sftp-server openssh-keygen shadow \
 && ssh-keygen -A \
 && adduser -D -s /bin/sh tester \
 && echo 'tester:pass123' | chpasswd \
 && mkdir -p /home/tester/.ssh && chmod 700 /home/tester/.ssh \
 && printf 'PasswordAuthentication yes\nKbdInteractiveAuthentication no\nSubsystem sftp internal-sftp\n' >> /etc/ssh/sshd_config
COPY authorized_keys /home/tester/.ssh/authorized_keys
RUN chown -R tester:tester /home/tester/.ssh && chmod 600 /home/tester/.ssh/authorized_keys
EXPOSE 22
CMD ["/usr/sbin/sshd", "-D", "-e"]
