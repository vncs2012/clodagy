# Clodagy 0.60.1 · Copiar e colar no primeiro pedido da sala

Em **Equipes → Conversa**, escolha o destinatário e cole o pedido com **Ctrl+V** ou **Colar**, ao lado de **Revisar rodada** ou **Enviar**. A colagem aceita texto e links. Em pedidos longos, a rolagem fica dentro do campo. O limite da rodada continua em 4.000 caracteres de pedido, além do espaço reservado para a menção.

![Primeiro pedido com a menção preservada e o botão Colar](chat/colagem-0.60.1/rascunho-escuro.png)

Use **Ctrl+C** para copiar uma seleção. Um clique com o botão direito dentro dela preserva o trecho para copiar ou substituir. Sem seleção, o menu oferece **Copiar texto**. **Ctrl+Z** desfaz a edição. Colar mantém a mensagem como rascunho. Com um destinatário direto, **Ctrl+Enter** abre a revisão da rodada.

![Menu de contexto com a seleção preservada](chat/colagem-0.60.1/menu-escuro.png)

## Verificação em 15 de dezembro de 2026

Os ensaios usaram perfis descartáveis e a área de transferência X11 do Xvfb. O atalho padrão para texto simples também funcionou na 0.60.0 neste ambiente. A sala antiga não oferecia o menu, o botão ou a leitura alternativa para formatos sem texto simples. Wayland não foi exercitado.

- No fluxo completo da skill, a menção foi preservada. Texto acentuado de duas linhas entrou uma única vez. A substituição pelo botão, o desfazer, a cópia e a colagem pelo menu e a leitura de um link em HTML passaram.
- A reabertura manteve o texto da sala separado do rascunho de Tarefas. A revisão recebeu a mensagem esperada e nenhuma chamada foi enviada à CLI.
- Em uma sala comum no tema claro, um teste adicional com `@todos` preservou 2.922 caracteres em 65 linhas ao copiar, recortar e colar.
- Passaram os 557 testes Rust, o Clippy nos dois perfis, a formatação e o Ruff dos scripts alterados. O executável abriu com glibc 2.35 e X11 do Ubuntu 22.04.
- Passaram os [62 cenários gráficos de integração](chat/colagem-0.60.1/cenarios.json) com o mesmo executável, SHA-256 `b08fa40ec40e626d4f1f5a9c723a8583fcb26e0822cf2b9689a233c890bdba39`.

Para reproduzir o cenário com a skill, use os [pré-requisitos da suíte de Equipes](../README.md#validar-a-integração-de-equipes) e execute este comando na raiz do código-fonte.

```sh
python3 -B scripts/validate_team_workspace.py --clipboard --out /tmp/clodagy-colagem
```

Veja também a [validação da 0.60.0](VALIDACAO-0.60.0.md) e o [editor de continuação de uma etapa](VALIDACAO-0.56.1.md).
