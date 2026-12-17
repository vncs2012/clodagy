# Clodagy 0.50.0 · Quadro da sala e conversas por papel

Em 15 de dezembro de 2026, os testes da versão Linux x86-64 usaram salas, perfis e projetos temporários. A Triagem concluiu um cartão, retomou a conversa depois de reiniciar o aplicativo e respondeu a um segundo pedido. Em um ensaio separado, a Triagem consultou a Pesquisa e recebeu a resposta na mesma conversa retomada.

| Quadro depois da primeira rodada | Prévia da continuação |
|---|---|
| ![Cartão concluído com acesso à conversa da Triagem](chat/quadro/quadro.png) | ![Triagem selecionada com duas mensagens, novo compartilhamento desligado](chat/quadro/retomar.png) |

## O que foi conferido

| Ensaio | Resultado |
|---|---|
| [Prévia e compartilhamento](chat/quadro/compartilhar.png) | Descartar o plano preservou o rascunho, a preferência anterior e os dois cartões. Nenhuma CLI recebeu um turno. Após confirmação, a simulação recebeu o quadro em JSON, com aspas e sinais de menor e maior escapados. |
| Continuidade | Ao reabrir, a mesma tarefa retomou a sessão da CLI por `thread/resume`. O novo pedido não repetiu a resposta anterior nem o quadro. Desativar a continuidade abriu outra tarefa e preservou as mensagens da anterior. O consumo simulado das três rodadas foi de 100, 48 e 58 tokens, respectivamente. |
| [Consulta após a retomada](chat/quadro/apoio.png) | O papel de apoio abriu uma conversa própria. A resposta voltou à Triagem original. A segunda rodada registrou 154 tokens simulados, somando 48 do pedido, 58 do apoio e 48 do retorno. O consumo da primeira rodada ficou fora dessa soma. |
| [Fechamento durante a execução](chat/quadro/interrompido.png) | Ao reabrir o aplicativo, a etapa estava interrompida e o cartão bloqueado. O cartão de referência permaneceu intacto. Não houve reenvio automático nem vínculo com a conversa incompleta. |
| [Celular](chat/quadro/celular.png) | Chromium e Playwright conferiram o quadro de leitura da sala, os quatro estados, a apresentação em tela estreita e a troca de sala. O ensaio da API verificou a suspensão de envios durante a consulta e a liberação ao final. |

## Cobertura e limites

- Passaram os **465 testes Rust**, incluindo os normalmente ignorados. A versão 0.49.0 passou nos 448 testes da base. A formatação e o Clippy em desenvolvimento e produção passaram com avisos tratados como erros. Ruff conferiu os três scripts Python e Node.js verificou a sintaxe de `mobile.js`.
- Passaram **22 cenários gráficos de desktop**. Os três cenários do quadro complementam os 19 de chat, paralelismo, pareceres, receitas e consultas entre papéis da [versão anterior](VALIDACAO-0.49.0.md).
- O executável abriu em X11 com as bibliotecas do Ubuntu 22.04 e glibc 2.35. Foram verificados a janela, os atalhos, a navegação entre telas e a saída. O verificador dos pacotes compara os binários e testa instalação, reinstalação e remoção com uma raiz e um banco de dados do dpkg temporários.
- O executável testado tem SHA-256 `d37696f4547f3911230a2812513b6591a1198f7b08751a0cef7f6df99745ed5d`. As somas dos pacotes ficam em `dist/SHA256SUMS`.
- Os testes de agentes usaram CLIs simuladas. Eles verificam o protocolo, o estado e a contabilização local. A qualidade das respostas, a cobrança dos provedores, a rede externa e o uso em um telefone físico ficaram fora do ensaio. Os testes móveis usaram um servidor local e um substituto inerte do Tailscale.

## Como reproduzir

Prepare o executável conforme o [guia de distribuição](../README.md#desenvolvimento-e-distribuição). Os cenários de desktop usam Xvfb, xdotool e Pillow. A integração também usa tmux e sockets locais. Os testes móveis exigem Node.js, Playwright e Chromium.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --release --all-targets -- -D warnings
cargo test --locked -- --include-ignored --test-threads=3
ruff check scripts/validate_team_board.py scripts/validate_team_chat.py scripts/validate_mobile.py
node --check assets/remote/mobile.js
for caso in standard support interrupted
do
    python3 -B scripts/validate_team_board.py --scenario "$caso" --out "/tmp/clodagy-quadro-$caso"
done
python3 -B scripts/validate_mobile.py --out /tmp/clodagy-mobile
python3 -B scripts/validate_mobile.py --delegation
python3 -B scripts/validate_distribution.py dist/clodagy_0.50.0_amd64.deb dist/clodagy-0.50.0-linux-x86_64.tar.gz
```

Os comandos para repetir os 19 cenários de `validate_team_chat.py` estão na [seção de reprodução da versão 0.49.0](VALIDACAO-0.49.0.md#reprodução).
