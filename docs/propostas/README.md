# Três propostas para o Clodagy

Comparador nativo para decidir como navegar entre sessões locais. As três propostas abrem com o mesmo projeto, os mesmos três terminais ilustrativos e a mesma sessão selecionada. Os conteúdos e os perfis são exemplos de design. O comparador guarda as interações apenas em memória.

| Proposta | Ao entrar | Ao trocar de sessão |
| --- | --- | --- |
| A · Foco | Uma árvore de projeto e sessões ao lado de um terminal amplo | Selecione outra sessão na lateral |
| B · Bancada | Duas sessões visíveis com um divisor ajustável | Escolha uma aba para trazer a sessão ao painel em foco |
| C · Índice | Uma tabela de sessões, perfis e executáveis acima do terminal | Selecione uma linha para inspecionar o terminal abaixo |

A navegação por projeto e sessão toma como referência o [T3 Code](https://t3.codes/). A organização em abas e painéis vem dos [terminais do Orca](https://github.com/stablyai/orca/blob/main/docs/site/content/docs/terminal.mdx). A terceira proposta combina a seleção de sessões com uma visão simultânea dos perfis do projeto.

Use os botões do rodapé ou as teclas **1**, **2** e **3** para comparar. **Nova sessão** permite experimentar a escolha de perfil. No diálogo, **Esc** volta ao projeto. O comparador é um exemplo separado do executável principal.

```sh
cargo run --locked --release --example layouts
```

A revisão visual considera janelas de 1280 × 800 e 960 × 640 e a navegação por mouse e teclado. No tamanho menor, os cabeçalhos se compactam e os terminais ajustam suas linhas à largura disponível.

A [revisão detalhada do layout A](revisao-a/README.md) inclui o comparador entre original e refinado e as capturas das interações.
