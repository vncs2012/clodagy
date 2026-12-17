# Clodagy 0.58.0 · Mensagens entre salas e Telegram

Em **Equipes → Chat de equipe**, abra uma conversa em grupo e selecione **Mensagens**, ao lado de **Pessoas**. A nova aba fica nas salas do aplicativo para computador. Em uma execução avulsa, abra uma sala pela lateral para acessá-la.

## Salas

Selecione outra sala ativa do mesmo projeto e use **Enviar mensagem**. A sala destinatária mostra a contagem de novas mensagens. Abra **Mensagens → Salas** para ler. **Responder** seleciona o remetente e dá foco ao campo de texto. Revise e envie quando quiser.

![Mensagem recebida com o botão Responder](chat/mensagens/recebida.png)

Cada sala guarda até 120 mensagens, limitadas a 96 KiB de texto e nomes. Cada envio aceita até 2.000 caracteres. As duas salas guardam o próprio histórico. Ao atingir o limite, as mensagens mais antigas saem daquela caixa. A troca entre salas requer um projeto em comum. Os comentários que os convidados podem consultar continuam separados em **Pessoas**.

## Telegram

Use um bot dedicado a uma sala, criado no [BotFather](https://t.me/BotFather). O Clodagy usa o `curl` do sistema em `/usr/bin/curl` e certificados HTTPS. A consulta manual consome a fila do bot, incluindo eventos que o Clodagy ignora. O [método getUpdates do Telegram](https://core.telegram.org/bots/api#getupdates) é incompatível com um webhook ativo. O Clodagy não remove webhooks.

1. Na aba **Mensagens → Telegram**, cole o token no campo protegido e clique em **Verificar bot**.
2. Clique em **Copiar link de vínculo**, abra o link no Telegram e toque em **Iniciar**. Guarde o link em sigilo. Ele identifica a primeira conversa privada que enviar o código correto dentro de cinco minutos. [Como funciona o link do Telegram](https://core.telegram.org/bots/features#deep-linking).
3. Volte ao Clodagy e clique em **Verificar vínculo**. Confira o bot e a conversa privada indicados.
4. Use **Buscar mensagens** para consultar até 20 atualizações por vez. Repita a busca se houver mais. O Clodagy aceita texto de até 4.000 caracteres da conversa privada vinculada.
5. Para enviar, digite o texto e use **Revisar envio**. Confira a conversa e a mensagem antes de clicar em **Confirmar envio**. Se o envio falhar, confira o Telegram antes de tentar novamente.

![Revisão de mensagem com bot simulado](chat/mensagens/revisar.png)

**Desconectar** libera a credencial da sessão. Depois de fechar o aplicativo, informe novamente o token do mesmo bot para retomar a consulta. **Desvincular** pede confirmação e permite escolher outra conversa. O vínculo, a posição de leitura e o histórico de mensagens ficam no perfil local. O histórico retém até 100 mensagens, com limite de 256 KiB de texto. Desvincular mantém o histórico e descarta o rascunho daquele canal.

## Verificações de 15 de dezembro de 2026

| Cenário | Resultado observado |
|---|---|
| [Destino e envio](chat/mensagens/enviada.png) | Duas salas com o mesmo nome trocaram mensagens por identificador. A outra sala, em projeto diferente, ficou fora da lista. Envio vazio ou sem destino ficou bloqueado. |
| [Resposta e reabertura](chat/mensagens/historico.png) | A resposta voltou à origem. A contagem de não lidas, o rascunho da conversa principal e os acentos sobreviveram à reabertura. |
| Isolamento | O convidado viu apenas os comentários compartilhados. Uma mensagem com `@todos` não iniciou agentes, criou rodada ou mudou o histórico da conversa principal. |
| [Vínculo](chat/mensagens/vincular.png) | A consulta aceitou o comando com o código exato. O texto de outro chat foi descartado. A segunda consulta avançou sem repetir mensagens. Os testes Rust cobriram validade do código, concorrência entre salas e reconexão com outro bot. |
| Falha no envio | O simulador retornou HTTP 429. O texto ficou disponível para revisão, sem reenvio automático. Após nova confirmação, o histórico recebeu uma cópia do envio confirmado. |
| [Reabertura do Telegram](chat/mensagens/reabrir.png) | O histórico reapareceu desconectado. O perfil salvo ficou sem o token, o código do vínculo, o texto rejeitado de outro usuário e o erro bruto do serviço. Reconexão e desvínculo passaram. |

Passaram 538 testes Rust, a formatação, o Clippy em desenvolvimento e produção e o Ruff nos scripts novos. O executável de produção passou pelo teste de mensagens entre salas, por 47 execuções gráficas de regressão de Equipes e pelos testes de painel móvel, decisões avançadas, supervisão, convidados e compatibilidade com as bibliotecas do Ubuntu 22.04.

A validação de interface do Telegram usou a mesma árvore de fontes em uma compilação separada, com o caminho do `curl` substituído por um simulador local. O executável de distribuição usa o caminho de sistema. Os testes de interface usaram perfis descartáveis, Xvfb e CLIs simuladas. A validação não incluiu bot real, entrega externa de mensagens ou aparelho físico.

SHA-256 do executável Linux x86-64 testado `79dcabc3838df144ff031ffd6906268016322577f96f352aa7a064628e188fe7`.

## Reprodução

Requer Python 3, Pillow, Xvfb, xdotool, xclip e as dependências de compilação do Clodagy. O teste das salas usa o binário em `target/release/clodagy`. O teste do Telegram compila uma cópia temporária com Cargo em modo offline e requer as dependências já disponíveis localmente.

```sh
python3 -B scripts/validate_team_messages.py --out /tmp/clodagy-058-salas
python3 -B scripts/validate_team_telegram.py --out /tmp/clodagy-058-telegram
```
